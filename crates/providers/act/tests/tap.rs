mod common;

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{FAIL, FAIL_LIST, info};
use doneyet_act::host::{ActProcess, Container, Host};
use doneyet_act::plan::{PlannedJob, container_name, parse_list};
use doneyet_act::{ActProvider, RUN_ID, TapMode, TapSession, find_act};
use doneyet_core::model::{Conclusion, Job, Phase};
use doneyet_core::ports::{PushSource, RunSource};
use jiff::Timestamp;

#[derive(Default)]
struct World {
    processes: Vec<ActProcess>,
    alive: bool,
    containers: Vec<Container>,
    steps: HashMap<String, u64>,
}

#[derive(Clone, Default)]
struct FakeHost(Arc<Mutex<World>>);

impl FakeHost {
    fn with(&self, f: impl FnOnce(&mut World)) {
        f(&mut self.0.lock().unwrap());
    }
}

impl Host for FakeHost {
    fn act_processes(&self) -> Vec<ActProcess> {
        self.0.lock().unwrap().processes.clone()
    }
    fn alive(&self, _pid: u32) -> bool {
        self.0.lock().unwrap().alive
    }
    fn containers(&self) -> Vec<Container> {
        self.0.lock().unwrap().containers.clone()
    }
    fn running_step(&self, container: &str) -> Option<u64> {
        self.0.lock().unwrap().steps.get(container).copied()
    }
    fn plan(&self, _process: &ActProcess) -> Vec<PlannedJob> {
        parse_list(FAIL_LIST)
    }
    fn read_file(&self, _path: &std::path::Path) -> Option<String> {
        None
    }
}

fn ts(raw: &str) -> Timestamp {
    raw.parse().expect("timestamp")
}

fn process(cwd: &str, args: &[&str], stdout: Option<PathBuf>) -> ActProcess {
    ActProcess {
        pid: 4242,
        args: args.iter().map(|arg| arg.to_string()).collect(),
        cwd: PathBuf::from(cwd),
        stdout,
        started_at: ts("2026-12-01T20:32:15Z"),
    }
}

fn container(job: &str, running: bool, project: &str, created: &str) -> Container {
    Container {
        name: container_name("ci", job),
        created: ts(created),
        running,
        mounts: vec![PathBuf::from("/var/run/act"), PathBuf::from(project)],
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("doneyet-tap-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir.canonicalize().expect("canonical")
}

async fn eventually<T>(
    provider: &ActProvider,
    mut check: impl FnMut(&[Job], &Phase) -> Option<T>,
) -> T {
    for _ in 0..500 {
        if let (Ok(run), Ok(jobs)) = (
            provider.get_run(RUN_ID).await,
            provider.list_jobs(RUN_ID).await,
        ) && let Some(value) = check(&jobs, &run.phase)
        {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let state = (
        provider.get_run(RUN_ID).await,
        provider.list_jobs(RUN_ID).await,
    );
    panic!("condition never held: {state:?}");
}

fn phase_of(jobs: &[Job], name: &str) -> Phase {
    jobs.iter()
        .find(|job| job.name == name)
        .map(|job| job.phase.clone())
        .unwrap_or_else(|| panic!("no job {name}"))
}

#[test]
fn finds_the_act_running_in_this_project() {
    let host = FakeHost::default();
    let project = scratch("find");
    std::fs::create_dir_all(project.join("src")).unwrap();
    let elsewhere = scratch("elsewhere");
    host.with(|world| {
        world.processes = vec![
            process(elsewhere.to_str().unwrap(), &["act"], None),
            process(project.to_str().unwrap(), &["act", "-l"], None),
            process(project.to_str().unwrap(), &["act", "push"], None),
        ];
    });
    let found = find_act(&host, &project).expect("found");
    assert_eq!(found.args, ["act", "push"]);
    assert!(
        find_act(&host, &project.join("src")).is_some(),
        "a subdirectory of the act project matches"
    );
    assert!(find_act(&host, &scratch("nothing")).is_none());
}

#[test]
fn act_started_with_a_directory_flag_matches_that_directory() {
    let host = FakeHost::default();
    let parent = scratch("parent");
    std::fs::create_dir_all(parent.join("app")).unwrap();
    host.with(|world| {
        world.processes = vec![process(
            parent.to_str().unwrap(),
            &["act", "-C", "app"],
            None,
        )];
    });
    assert!(find_act(&host, &parent.join("app")).is_some());
}

#[test]
fn json_written_to_a_file_is_followed_otherwise_docker_is_watched() {
    let dir = scratch("mode");
    let file = dir.join("act.jsonl");
    std::fs::write(&file, "").unwrap();
    let cwd = dir.to_str().unwrap();
    assert_eq!(
        TapMode::for_process(&process(cwd, &["act", "--json"], Some(file.clone()))),
        TapMode::Stream(file.clone())
    );
    assert_eq!(
        TapMode::for_process(&process(cwd, &["act"], Some(file.clone()))),
        TapMode::Docker { rm: false }
    );
    assert_eq!(
        TapMode::for_process(&process(cwd, &["act", "--json", "--rm"], None)),
        TapMode::Docker { rm: true }
    );
}

#[tokio::test]
async fn a_json_file_is_followed_live_until_act_exits() {
    let dir = scratch("follow");
    let path = dir.join("act.jsonl");
    let mut file = std::fs::File::create(&path).unwrap();
    let host = FakeHost::default();
    host.with(|world| world.alive = true);
    let proc = process(
        dir.to_str().unwrap(),
        &["act", "--json"],
        Some(path.clone()),
    );
    let session = TapSession::attach(
        Arc::new(host.clone()),
        proc,
        info(),
        Duration::from_millis(5),
    );
    let provider = session.provider().clone();
    let (head, _) = FAIL.split_at(FAIL.find("Run Main Unit tests").unwrap());
    let cut = head.rfind('\n').unwrap() + 1;
    file.write_all(&FAIL.as_bytes()[..cut]).unwrap();
    eventually(&provider, |jobs, phase| {
        (*phase == Phase::InProgress && phase_of(jobs, "build") == Phase::Done(Conclusion::Success))
            .then_some(())
    })
    .await;
    file.write_all(&FAIL.as_bytes()[cut..]).unwrap();
    eventually(&provider, |jobs, _| {
        (phase_of(jobs, "test") == Phase::Done(Conclusion::Failure)).then_some(())
    })
    .await;
    assert!(
        provider.get_run(RUN_ID).await.unwrap().phase.is_active(),
        "act still running"
    );
    host.with(|world| world.alive = false);
    let phase = eventually(&provider, |_, phase| {
        phase.is_terminal().then(|| phase.clone())
    })
    .await;
    assert_eq!(phase, Phase::Done(Conclusion::Failure));
    let jobs = provider.list_jobs(RUN_ID).await.unwrap();
    assert_eq!(phase_of(&jobs, "deploy"), Phase::Done(Conclusion::Skipped));
}

#[tokio::test]
async fn a_last_line_without_a_newline_still_counts_once_act_exits() {
    let dir = scratch("unterminated");
    let path = dir.join("act.jsonl");
    let result = FAIL.find(r#""jobResult":"failure""#).unwrap();
    let end = result + FAIL[result..].find('\n').unwrap();
    std::fs::write(&path, &FAIL[..end]).unwrap();
    let proc = process(
        dir.to_str().unwrap(),
        &["act", "--json"],
        Some(path.clone()),
    );
    let session = TapSession::attach(
        Arc::new(FakeHost::default()),
        proc,
        info(),
        Duration::from_millis(5),
    );
    let provider = session.provider().clone();
    let phase = eventually(&provider, |_, phase| {
        phase.is_terminal().then(|| phase.clone())
    })
    .await;
    assert_eq!(phase, Phase::Done(Conclusion::Failure));
    let jobs = provider.list_jobs(RUN_ID).await.unwrap();
    assert_eq!(phase_of(&jobs, "test"), Phase::Done(Conclusion::Failure));
}

#[cfg(unix)]
#[tokio::test]
async fn an_unreadable_json_file_ends_the_run_without_jobs() {
    use std::os::unix::fs::PermissionsExt;

    let dir = scratch("unreadable");
    let path = dir.join("act.jsonl");
    std::fs::write(&path, FAIL).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&path).is_ok() {
        return;
    }
    let host = FakeHost::default();
    host.with(|world| world.alive = true);
    let proc = process(
        dir.to_str().unwrap(),
        &["act", "--json"],
        Some(path.clone()),
    );
    let session = TapSession::attach(Arc::new(host), proc, info(), Duration::from_millis(5));
    assert_eq!(session.mode(), Some(&TapMode::Stream(path.clone())));
    let provider = session.provider().clone();
    let mut error = None;
    for _ in 0..500 {
        if let Err(found) = provider.get_run(RUN_ID).await {
            error = Some(found);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let error = error.expect("the run ends");
    assert!(
        error.to_string().contains("without running any job"),
        "{error}"
    );
}

#[tokio::test]
async fn docker_shows_jobs_coarsely_and_infers_the_result() {
    let project = scratch("docker");
    let project_str = project.to_str().unwrap().to_string();
    let host = FakeHost::default();
    host.with(|world| world.alive = true);
    let proc = process(&project_str, &["act"], None);
    let session = TapSession::attach(
        Arc::new(host.clone()),
        proc,
        info(),
        Duration::from_millis(5),
    );
    assert_eq!(session.mode(), Some(&TapMode::Docker { rm: false }));
    let provider = session.provider().clone();
    eventually(&provider, |jobs, phase| {
        (*phase == Phase::Queued && jobs.len() == 3).then_some(())
    })
    .await;
    host.with(|world| {
        world.containers = vec![
            container("build", true, &project_str, "2026-12-01T20:32:16Z"),
            container("test", false, &project_str, "2026-11-30T10:00:00Z"),
            container(
                "deploy",
                true,
                "/some/other/project",
                "2026-12-01T20:32:16Z",
            ),
        ];
        world.steps.insert(container_name("ci", "build"), 1);
    });
    eventually(&provider, |jobs, phase| {
        let build = jobs.iter().find(|job| job.name == "build")?;
        let steps: Vec<(&str, &Phase)> = build
            .steps
            .iter()
            .map(|s| (s.name.as_str(), &s.phase))
            .collect();
        (*phase == Phase::InProgress
            && build.phase == Phase::InProgress
            && steps
                == [
                    ("step 1", &Phase::Done(Conclusion::Success)),
                    ("step 2", &Phase::InProgress),
                ]
            && phase_of(jobs, "test") == Phase::Queued
            && phase_of(jobs, "deploy") == Phase::Queued)
            .then_some(())
    })
    .await;
    host.with(|world| {
        world.containers = vec![container(
            "test",
            true,
            &project_str,
            "2026-12-01T20:32:19Z",
        )];
    });
    eventually(&provider, |jobs, _| {
        (phase_of(jobs, "build") == Phase::Done(Conclusion::Success)
            && phase_of(jobs, "test") == Phase::InProgress)
            .then_some(())
    })
    .await;
    host.with(|world| world.alive = false);
    let phase = eventually(&provider, |_, phase| {
        phase.is_terminal().then(|| phase.clone())
    })
    .await;
    assert_eq!(phase, Phase::Done(Conclusion::Failure));
    let jobs = provider.list_jobs(RUN_ID).await.unwrap();
    assert_eq!(phase_of(&jobs, "test"), Phase::Done(Conclusion::Failure));
    assert_eq!(phase_of(&jobs, "deploy"), Phase::Done(Conclusion::Skipped));
}

#[tokio::test]
async fn with_rm_docker_cannot_tell_pass_from_fail() {
    let project = scratch("rm");
    let project_str = project.to_str().unwrap().to_string();
    let host = FakeHost::default();
    host.with(|world| {
        world.alive = true;
        world.containers = vec![container(
            "build",
            true,
            &project_str,
            "2026-12-01T20:32:16Z",
        )];
    });
    let proc = process(&project_str, &["act", "--rm"], None);
    let session = TapSession::attach(
        Arc::new(host.clone()),
        proc,
        info(),
        Duration::from_millis(5),
    );
    let provider = session.provider().clone();
    eventually(&provider, |jobs, _| {
        (phase_of(jobs, "build") == Phase::InProgress).then_some(())
    })
    .await;
    host.with(|world| {
        world.containers.clear();
        world.alive = false;
    });
    let phase = eventually(&provider, |_, phase| {
        phase.is_terminal().then(|| phase.clone())
    })
    .await;
    assert_eq!(phase, Phase::Done(Conclusion::Neutral));
}

#[tokio::test]
async fn with_rm_a_container_left_behind_when_act_exits_is_neutral() {
    let project = scratch("rm-left");
    let project_str = project.to_str().unwrap().to_string();
    let host = FakeHost::default();
    host.with(|world| {
        world.alive = true;
        world.containers = vec![container(
            "build",
            true,
            &project_str,
            "2026-12-01T20:32:16Z",
        )];
    });
    let proc = process(&project_str, &["act", "--rm"], None);
    let session = TapSession::attach(
        Arc::new(host.clone()),
        proc,
        info(),
        Duration::from_millis(5),
    );
    let provider = session.provider().clone();
    eventually(&provider, |jobs, _| {
        (phase_of(jobs, "build") == Phase::InProgress).then_some(())
    })
    .await;
    host.with(|world| world.alive = false);
    let phase = eventually(&provider, |_, phase| {
        phase.is_terminal().then(|| phase.clone())
    })
    .await;
    assert_eq!(phase, Phase::Done(Conclusion::Neutral));
    let jobs = provider.list_jobs(RUN_ID).await.unwrap();
    assert_eq!(phase_of(&jobs, "build"), Phase::Done(Conclusion::Neutral));
}

#[tokio::test]
async fn a_stream_can_be_read_from_any_reader() {
    let session = TapSession::from_reader(std::io::Cursor::new(FAIL.as_bytes().to_vec()), info());
    assert_eq!(session.mode(), None);
    let phase = eventually(session.provider(), |_, phase| {
        phase.is_terminal().then(|| phase.clone())
    })
    .await;
    assert_eq!(phase, Phase::Done(Conclusion::Failure));
}

#[tokio::test]
async fn the_push_source_wakes_for_the_local_run() {
    let session = TapSession::from_reader(std::io::Cursor::new(FAIL.as_bytes().to_vec()), info());
    let mut push = session.push_source();
    let hint = tokio::time::timeout(Duration::from_secs(5), push.wait())
        .await
        .expect("a hint arrives")
        .expect("act push never fails");
    assert_eq!(hint.repo, info().repo);
    assert_eq!(hint.run_id, Some(RUN_ID));
}
