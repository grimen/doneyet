use std::path::PathBuf;

use doneyet_act::host::{parse_etime, parse_inspect, parse_lsof, parse_ps, parse_top_step};
use jiff::Timestamp;

#[test]
fn ps_finds_act_processes_and_their_start() {
    let now: Timestamp = "2026-12-01T20:57:52Z".parse().expect("ts");
    let output = "  101       00:10 /bin/zsh -l\n32078       00:04 act --json -P ubuntu-latest=node:20-bookworm-slim\n  777    01:00:00 /opt/homebrew/bin/act push\n  778       00:01 /usr/bin/react-scripts start\n";
    let found = parse_ps(output, now);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].0, 32078);
    assert_eq!(
        found[0].1,
        "2026-12-01T20:57:48Z".parse::<Timestamp>().unwrap()
    );
    assert_eq!(
        found[0].2,
        ["act", "--json", "-P", "ubuntu-latest=node:20-bookworm-slim"]
    );
    assert_eq!(found[1].2, ["/opt/homebrew/bin/act", "push"]);
}

#[test]
fn etime_covers_minutes_hours_and_days() {
    assert_eq!(parse_etime("00:04"), Some(4));
    assert_eq!(parse_etime("01:02:03"), Some(3723));
    assert_eq!(parse_etime("2-01:00:00"), Some(2 * 86_400 + 3600));
    assert_eq!(parse_etime("soon"), None);
}

#[test]
fn lsof_gives_cwd_and_stdout() {
    let output = "p32078\nfcwd\nn/work/slow\nf1\nn/work/live.jsonl\n";
    assert_eq!(
        parse_lsof(output),
        (
            Some(PathBuf::from("/work/slow")),
            Some(PathBuf::from("/work/live.jsonl"))
        )
    );
    assert_eq!(
        parse_lsof("p1\nfcwd\nn/work\n"),
        (Some(PathBuf::from("/work")), None)
    );
}

#[test]
fn inspect_lists_containers_with_mounts() {
    let output = "/act-ci-slow-1ee9|2026-12-01T20:57:48.395186715Z|true|/opt/hostedtoolcache;/var/run/act;/work/slow;\n/act-ci-test-4dd2|2026-12-01T20:32:20Z|false|/work/other;\n";
    let containers = parse_inspect(output);
    assert_eq!(containers.len(), 2);
    assert_eq!(containers[0].name, "act-ci-slow-1ee9");
    assert!(containers[0].running);
    assert_eq!(
        containers[0].created,
        "2026-12-01T20:57:48.395186715Z"
            .parse::<Timestamp>()
            .unwrap()
    );
    assert!(containers[0].mounts.contains(&PathBuf::from("/work/slow")));
    assert!(!containers[1].running);
}

#[test]
fn top_shows_the_running_step_number() {
    let output = "PID                 COMMAND\n3560626             tail -f /dev/null\n3560910             bash -e /var/run/act/workflow/0\n3561538             sleep 2\n";
    assert_eq!(parse_top_step(output), Some(0));
    assert_eq!(
        parse_top_step("PID COMMAND\n1 tail -f /dev/null\n2 sh -e /var/run/act/workflow/3\n"),
        Some(3)
    );
    assert_eq!(parse_top_step("PID COMMAND\n1 tail -f /dev/null\n"), None);
}

mod common;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use doneyet_act::host::{ActProcess, Host, System, SystemHost};

const NOW: &str = "2026-12-01T20:57:52Z";
const PS: &str = "  101       00:10 /bin/zsh -l\n32078       00:04 act --json -P ubuntu-latest=node:20-bookworm-slim\n";
const INSPECT_FORMAT: &str =
    "{{.Name}}|{{.Created}}|{{.State.Running}}|{{range .Mounts}}{{.Destination}};{{end}}";

#[derive(Default)]
struct FakeSystem {
    outputs: HashMap<String, String>,
    links: HashMap<PathBuf, PathBuf>,
    dirs: Vec<PathBuf>,
    calls: Mutex<Vec<(String, Option<PathBuf>)>>,
}

impl FakeSystem {
    fn answer(mut self, command: &str, stdout: &str) -> Self {
        self.outputs.insert(command.to_string(), stdout.to_string());
        self
    }

    fn link(mut self, from: &str, to: &str) -> Self {
        self.links.insert(PathBuf::from(from), PathBuf::from(to));
        self
    }

    fn dir(mut self, path: &str) -> Self {
        self.dirs.push(PathBuf::from(path));
        self
    }

    fn calls(&self) -> Vec<(String, Option<PathBuf>)> {
        self.calls.lock().expect("calls").clone()
    }

    fn commands(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .map(|(command, _)| command)
            .collect()
    }
}

impl System for FakeSystem {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Option<String> {
        let command = std::iter::once(program)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ");
        self.calls
            .lock()
            .expect("calls")
            .push((command.clone(), cwd.map(Path::to_path_buf)));
        self.outputs.get(&command).cloned()
    }

    fn exists(&self, path: &Path) -> bool {
        self.dirs.iter().any(|dir| dir == path)
    }

    fn read_link(&self, path: &Path) -> Option<PathBuf> {
        self.links.get(path).cloned()
    }

    fn read_to_string(&self, _path: &Path) -> Option<String> {
        None
    }

    fn now(&self) -> Timestamp {
        NOW.parse().expect("now")
    }
}

fn act_process(args: &[&str]) -> ActProcess {
    ActProcess {
        pid: 32078,
        args: args.iter().map(|arg| arg.to_string()).collect(),
        cwd: PathBuf::from("/work/slow"),
        stdout: None,
        started_at: NOW.parse().expect("ts"),
    }
}

#[test]
fn act_processes_reads_cwd_and_stdout_from_lsof_without_proc() {
    let system = FakeSystem::default()
        .answer("ps -axo pid=,etime=,args=", PS)
        .answer(
            "lsof -a -p 32078 -d cwd,1 -Fn",
            "p32078\nfcwd\nn/work/slow\nf1\nn/work/live.jsonl\n",
        );
    let found = system.act_processes();
    assert_eq!(
        found,
        [ActProcess {
            pid: 32078,
            args: ["act", "--json", "-P", "ubuntu-latest=node:20-bookworm-slim"]
                .map(String::from)
                .to_vec(),
            cwd: PathBuf::from("/work/slow"),
            stdout: Some(PathBuf::from("/work/live.jsonl")),
            started_at: "2026-12-01T20:57:48Z".parse().expect("ts"),
        }]
    );
}

#[test]
fn act_processes_reads_proc_links_where_proc_exists() {
    let system = FakeSystem::default()
        .answer("ps -axo pid=,etime=,args=", PS)
        .dir("/proc/32078")
        .link("/proc/32078/cwd", "/work/slow")
        .link("/proc/32078/fd/1", "/work/live.jsonl");
    let found = system.act_processes();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].cwd, PathBuf::from("/work/slow"));
    assert_eq!(found[0].stdout, Some(PathBuf::from("/work/live.jsonl")));
    assert!(
        !system.commands().iter().any(|c| c.starts_with("lsof")),
        "{:?}",
        system.commands()
    );
}

#[test]
fn act_processes_skips_processes_whose_directory_is_unknown() {
    let with_proc = FakeSystem::default()
        .answer("ps -axo pid=,etime=,args=", PS)
        .dir("/proc/32078")
        .link("/proc/32078/fd/1", "/work/live.jsonl");
    assert!(with_proc.act_processes().is_empty());
    let lsof_fails = FakeSystem::default().answer("ps -axo pid=,etime=,args=", PS);
    assert!(lsof_fails.act_processes().is_empty());
    let lsof_without_cwd = FakeSystem::default()
        .answer("ps -axo pid=,etime=,args=", PS)
        .answer(
            "lsof -a -p 32078 -d cwd,1 -Fn",
            "p32078\nf1\nn/work/live.jsonl\n",
        );
    assert!(lsof_without_cwd.act_processes().is_empty());
}

#[test]
fn act_processes_is_empty_when_ps_fails() {
    assert!(FakeSystem::default().act_processes().is_empty());
}

#[test]
fn alive_asks_ps_about_the_pid() {
    let system = FakeSystem::default().answer("ps -p 32078", "  PID TTY TIME CMD\n32078 act\n");
    assert!(system.alive(32078));
    assert!(!system.alive(4242));
}

#[test]
fn containers_inspects_every_act_container() {
    let system = FakeSystem::default()
        .answer(
            "docker ps -a --filter name=^act- --format {{.Names}}",
            "act-ci-slow-1ee9\nact-ci-test-4dd2\n",
        )
        .answer(
            &format!("docker inspect --format {INSPECT_FORMAT} act-ci-slow-1ee9 act-ci-test-4dd2"),
            "/act-ci-slow-1ee9|2026-12-01T20:57:48Z|true|/work/slow;\n/act-ci-test-4dd2|2026-12-01T20:32:20Z|false|\n",
        );
    let containers = system.containers();
    let names: Vec<&str> = containers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["act-ci-slow-1ee9", "act-ci-test-4dd2"]);
    assert!(containers[0].running);
    assert_eq!(containers[0].mounts, [PathBuf::from("/work/slow")]);
}

#[test]
fn containers_skips_inspect_when_there_are_none() {
    let system =
        FakeSystem::default().answer("docker ps -a --filter name=^act- --format {{.Names}}", "\n");
    assert!(system.containers().is_empty());
    assert_eq!(system.commands().len(), 1, "{:?}", system.commands());
}

#[test]
fn containers_is_empty_without_docker_or_when_inspect_fails() {
    assert!(FakeSystem::default().containers().is_empty());
    let inspect_fails = FakeSystem::default().answer(
        "docker ps -a --filter name=^act- --format {{.Names}}",
        "act-ci-slow-1ee9\n",
    );
    assert!(inspect_fails.containers().is_empty());
}

#[test]
fn running_step_reads_docker_top() {
    let system = FakeSystem::default().answer(
        "docker top act-ci-slow-1ee9 -o pid,args",
        "PID COMMAND\n1 tail -f /dev/null\n2 bash -e /var/run/act/workflow/2\n",
    );
    assert_eq!(system.running_step("act-ci-slow-1ee9"), Some(2));
    assert_eq!(system.running_step("act-ci-gone-0000"), None);
}

#[test]
fn plan_lists_the_same_invocation_in_its_directory() {
    let system = FakeSystem::default().answer(
        "/opt/homebrew/bin/act -l push -P ubuntu-latest=node:20",
        common::FAIL_LIST,
    );
    let process = act_process(&[
        "/opt/homebrew/bin/act",
        "push",
        "--json",
        "--rm",
        "-q",
        "--quiet",
        "-P",
        "ubuntu-latest=node:20",
    ]);
    let jobs = system.plan(&process);
    let ids: Vec<&str> = jobs.iter().map(|job| job.job_id.as_str()).collect();
    assert_eq!(ids, ["build", "test", "deploy"]);
    assert_eq!(
        system.calls(),
        [(
            "/opt/homebrew/bin/act -l push -P ubuntu-latest=node:20".to_string(),
            Some(PathBuf::from("/work/slow"))
        )]
    );
}

#[test]
fn plan_falls_back_to_act_and_to_nothing_on_failure() {
    let system = FakeSystem::default();
    assert!(system.plan(&act_process(&[])).is_empty());
    assert_eq!(system.commands(), ["act -l"]);
}

#[cfg(unix)]
#[test]
fn system_host_runs_commands_in_a_directory() {
    let dir = std::env::temp_dir().canonicalize().expect("temp dir");
    let pwd = SystemHost.run("pwd", &[], Some(&dir)).expect("pwd runs");
    assert_eq!(Path::new(pwd.trim()), dir);
    assert_eq!(
        SystemHost.run("sh", &["-c", "echo hi"], None).as_deref(),
        Some("hi\n")
    );
    assert_eq!(SystemHost.run("false", &[], None), None);
    assert_eq!(
        SystemHost.run("doneyet-definitely-not-a-program", &[], None),
        None
    );
}

#[cfg(unix)]
#[test]
fn system_host_reads_links_and_checks_paths() {
    let dir = std::env::temp_dir().join(format!("doneyet-host-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let link = dir.join("link");
    std::os::unix::fs::symlink("/work/slow", &link).expect("symlink");
    assert!(SystemHost.exists(&dir));
    assert!(!SystemHost.exists(&dir.join("missing")));
    assert_eq!(
        SystemHost.read_link(&link),
        Some(PathBuf::from("/work/slow"))
    );
    assert_eq!(SystemHost.read_link(&dir), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn system_host_sees_this_process_alive() {
    assert!(SystemHost.alive(std::process::id()));
}

#[test]
fn system_host_reads_the_wall_clock() {
    let before = Timestamp::now();
    let now = SystemHost.now();
    assert!(before <= now && now <= Timestamp::now(), "{now}");
}

#[test]
fn project_dir_follows_act_directory_flags() {
    assert_eq!(
        act_process(&["act", "-C", "sub"]).project_dir(),
        PathBuf::from("/work/slow/sub")
    );
    assert_eq!(
        act_process(&["act", "--directory", "/elsewhere"]).project_dir(),
        PathBuf::from("/elsewhere")
    );
    assert_eq!(
        act_process(&["act", "--directory=sub"]).project_dir(),
        PathBuf::from("/work/slow/sub")
    );
    assert_eq!(
        act_process(&["act", "push", "-C"]).project_dir(),
        PathBuf::from("/work/slow")
    );
}

#[test]
fn etime_rejects_odd_shapes() {
    assert_eq!(parse_etime("42"), None);
    assert_eq!(parse_etime("1:02:03:04"), None);
    assert_eq!(parse_etime("x-01:00"), None);
}

#[test]
fn lsof_ignores_other_descriptors() {
    assert_eq!(
        parse_lsof("p1\nftxt\nn/usr/bin/act\nfcwd\nn/work\nf2\nn/dev/ttys001\n"),
        (Some(PathBuf::from("/work")), None)
    );
}
