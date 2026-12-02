mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::{FAIL, FAIL_LIST, feed, info, planned_fail_run};
use doneyet_act::host::{ActProcess, Container, Host};
use doneyet_act::plan::{PlannedJob, parse_list};
use doneyet_act::{ActProvider, RUN_ID, TapSession};
use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_core::ports::{GraphSource, RunSource};

const CI: &str = include_str!("../fixtures/ci.yml");

#[derive(Default)]
struct Files {
    plan: String,
    files: HashMap<PathBuf, String>,
}

impl Files {
    fn plan(mut self, plan: &str) -> Self {
        self.plan = plan.to_string();
        self
    }

    fn file(mut self, path: &str, contents: &str) -> Self {
        self.files.insert(PathBuf::from(path), contents.to_string());
        self
    }
}

impl Host for Files {
    fn act_processes(&self) -> Vec<ActProcess> {
        Vec::new()
    }
    fn alive(&self, _pid: u32) -> bool {
        false
    }
    fn containers(&self) -> Vec<Container> {
        Vec::new()
    }
    fn running_step(&self, _container: &str) -> Option<u64> {
        None
    }
    fn plan(&self, _process: &ActProcess) -> Vec<PlannedJob> {
        parse_list(&self.plan)
    }
    fn read_file(&self, path: &Path) -> Option<String> {
        self.files.get(path).cloned()
    }
}

fn process(args: &[&str]) -> ActProcess {
    ActProcess {
        pid: 4242,
        args: args.iter().map(|arg| arg.to_string()).collect(),
        cwd: PathBuf::from("/work/api"),
        stdout: None,
        started_at: "2026-12-01T20:32:15Z".parse().expect("timestamp"),
    }
}

async fn graph_of(host: Files, args: &[&str]) -> Option<JobGraph> {
    let session = TapSession::attach(
        Arc::new(host),
        process(args),
        info(),
        Duration::from_millis(5),
    );
    let run = planned_fail_run().run().expect("queued run");
    session
        .provider()
        .job_graph(&run)
        .await
        .expect("job_graph never errors for act")
}

fn node(key: &str, name: &str, needs: &[&str]) -> GraphNode {
    GraphNode {
        key: key.to_string(),
        name: name.to_string(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
    }
}

fn ci_graph() -> JobGraph {
    JobGraph {
        nodes: vec![
            node("build", "build", &[]),
            node("test", "test", &["build"]),
            node("deploy", "deploy", &["test"]),
        ],
    }
}

#[tokio::test]
async fn reads_the_workflow_file_from_the_project_workflows_dir() {
    let host = Files::default()
        .plan(FAIL_LIST)
        .file("/work/api/.github/workflows/ci.yml", CI);
    assert_eq!(graph_of(host, &["act"]).await, Some(ci_graph()));
}

#[tokio::test]
async fn the_project_dir_follows_the_directory_flag() {
    let host = Files::default()
        .plan(FAIL_LIST)
        .file("/work/api/app/.github/workflows/ci.yml", CI);
    assert_eq!(
        graph_of(host, &["act", "-C", "app"]).await,
        Some(ci_graph())
    );
}

#[tokio::test]
async fn a_workflows_flag_naming_a_file_is_read_directly() {
    let host = Files::default()
        .plan(FAIL_LIST)
        .file("/work/api/app/flows/ci.yml", CI);
    assert_eq!(
        graph_of(host, &["act", "--directory=app", "-W", "flows/ci.yml"]).await,
        Some(ci_graph())
    );
}

#[tokio::test]
async fn a_workflows_flag_naming_a_directory_holds_the_planned_files() {
    let host = Files::default()
        .plan(FAIL_LIST)
        .file("/work/api/flows/ci.yml", CI);
    assert_eq!(
        graph_of(host.plan(FAIL_LIST), &["act", "--workflows=flows/"]).await,
        Some(ci_graph())
    );
    let host = Files::default()
        .plan(FAIL_LIST)
        .file("/elsewhere/ci.yml", CI);
    assert_eq!(
        graph_of(host, &["act", "--workflows", "/elsewhere"]).await,
        Some(ci_graph())
    );
}

#[tokio::test]
async fn jobs_act_does_not_run_are_left_out() {
    let workflow = "jobs:\n  lint: {}\n  build:\n    needs: lint\n  test:\n    needs: [build, lint]\n  deploy:\n    needs: test\n";
    let host = Files::default()
        .plan(FAIL_LIST)
        .file("/work/api/.github/workflows/ci.yml", workflow);
    assert_eq!(graph_of(host, &["act"]).await, Some(ci_graph()));
}

#[tokio::test]
async fn several_workflows_get_keys_prefixed_with_their_file() {
    let plan = "Stage  Job ID   Job name  Workflow name  Workflow file  Events\n0      build    build     ci             ci.yml         push\n0      build    Build     release        release.yml    push\n1      publish  publish   release        release.yml    push\n";
    let host = Files::default()
        .plan(plan)
        .file("/work/api/.github/workflows/ci.yml", "jobs:\n  build: {}\n")
        .file(
            "/work/api/.github/workflows/release.yml",
            "jobs:\n  build:\n    name: Build\n  publish:\n    needs: build\n",
        );
    assert_eq!(
        graph_of(host, &["act"]).await,
        Some(JobGraph {
            nodes: vec![
                node("ci.yml/build", "build", &[]),
                node("release.yml/build", "Build", &[]),
                node("release.yml/publish", "publish", &["release.yml/build"]),
            ],
        })
    );
}

#[tokio::test]
async fn matrix_jobs_match_the_numbered_names_act_gives_them() {
    let workflow = "jobs:\n  build:\n    strategy:\n      matrix:\n        os: [a, b]\n  test:\n    name: Test ${{ matrix.os }}\n    needs: build\n    strategy:\n      matrix:\n        os: [a, b]\n  deploy:\n    needs: test\n";
    let host = Files::default()
        .plan(FAIL_LIST)
        .file("/work/api/.github/workflows/ci.yml", workflow);
    let graph = graph_of(host, &["act"]).await.expect("graph");
    assert_eq!(graph.nodes[0].name, "build-${{ matrix }}");
    assert_eq!(graph.nodes[1].name, "Test ${{ matrix.os }}");
    for (job, key) in [
        ("build-1", "build"),
        ("build-2", "build"),
        ("Test a-1", "test"),
        ("Test ${{ matrix.os }}", "test"),
        ("deploy", "deploy"),
    ] {
        assert_eq!(
            graph.node_for(job).map(|node| node.key.as_str()),
            Some(key),
            "{job}"
        );
    }
}

#[tokio::test]
async fn a_missing_workflow_file_means_no_graph() {
    let host = Files::default().plan(FAIL_LIST);
    assert_eq!(graph_of(host, &["act"]).await, None);
}

#[tokio::test]
async fn a_workflow_file_that_does_not_parse_means_no_graph() {
    let host = Files::default()
        .plan(FAIL_LIST)
        .file("/work/api/.github/workflows/ci.yml", "jobs: [oops\n");
    assert_eq!(graph_of(host, &["act"]).await, None);
}

#[tokio::test]
async fn without_a_plan_there_is_no_graph() {
    let host = Files::default().file("/work/api/.github/workflows/ci.yml", CI);
    assert_eq!(graph_of(host, &["act"]).await, None);
}

#[tokio::test]
async fn a_stream_without_an_act_process_has_no_graph() {
    let session = TapSession::from_reader(std::io::Cursor::new(FAIL.as_bytes().to_vec()), info());
    let mut run = planned_fail_run();
    feed(&mut run, FAIL);
    let run = run.run().expect("run");
    assert_eq!(session.provider().job_graph(&run).await.expect("ok"), None);
}

#[tokio::test]
async fn the_streamed_jobs_all_belong_to_a_node() {
    let mut run = planned_fail_run();
    feed(&mut run, FAIL);
    run.finish();
    let provider = ActProvider::new(run).with_graph(ci_graph());
    let jobs = provider.list_jobs(RUN_ID).await.expect("jobs");
    let run = provider.get_run(RUN_ID).await.expect("run");
    let graph = provider.job_graph(&run).await.expect("ok").expect("graph");
    for job in &jobs {
        assert!(graph.node_for(&job.name).is_some(), "{}", job.name);
    }
}

#[test]
fn the_real_file_system_reads_workflow_files() {
    use doneyet_act::host::SystemHost;
    let dir = std::env::temp_dir().join(format!("doneyet-act-graph-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch");
    let file = dir.join("ci.yml");
    std::fs::write(&file, CI).expect("write");
    assert_eq!(SystemHost.read_file(&file).as_deref(), Some(CI));
    assert_eq!(SystemHost.read_file(&dir.join("missing.yml")), None);
    let _ = std::fs::remove_dir_all(&dir);
}
