use std::path::{Path, PathBuf};
use std::process::Command;

use jiff::Timestamp;

use crate::plan::{self, PlannedJob};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActProcess {
    pub pid: u32,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub stdout: Option<PathBuf>,
    pub started_at: Timestamp,
}

impl ActProcess {
    pub fn project_dir(&self) -> PathBuf {
        match self.flag_value("-C", "--directory") {
            Some(dir) => self.cwd.join(dir),
            None => self.cwd.clone(),
        }
    }

    pub fn workflow_file(&self, file: &str) -> PathBuf {
        let project = self.project_dir();
        match self.flag_value("-W", "--workflows") {
            Some(workflows) => {
                let workflows = project.join(workflows);
                if workflows.ends_with(file) {
                    workflows
                } else {
                    workflows.join(file)
                }
            }
            None => project.join(".github").join("workflows").join(file),
        }
    }

    fn flag_value(&self, short: &str, long: &str) -> Option<&str> {
        let mut args = self.args.iter();
        while let Some(arg) = args.next() {
            if arg == short || arg == long {
                return args.next().map(String::as_str);
            }
            if let Some(value) = arg
                .strip_prefix(long)
                .and_then(|rest| rest.strip_prefix('='))
            {
                return Some(value);
            }
        }
        None
    }

    pub fn is_listing(&self) -> bool {
        self.args.iter().skip(1).any(|arg| {
            matches!(
                arg.as_str(),
                "-l" | "--list" | "-g" | "--graph" | "--version" | "-h" | "--help" | "--bug-report"
            )
        })
    }

    pub fn has_flag(&self, flag: &str) -> bool {
        self.args.iter().skip(1).any(|arg| arg == flag)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub name: String,
    pub created: Timestamp,
    pub running: bool,
    pub mounts: Vec<PathBuf>,
}

pub trait Host: Send + Sync + 'static {
    fn act_processes(&self) -> Vec<ActProcess>;
    fn alive(&self, pid: u32) -> bool;
    fn containers(&self) -> Vec<Container>;
    fn running_step(&self, container: &str) -> Option<u64>;
    fn plan(&self, process: &ActProcess) -> Vec<PlannedJob>;
    fn read_file(&self, path: &Path) -> Option<String>;
}

pub trait System: Send + Sync + 'static {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Option<String>;
    fn exists(&self, path: &Path) -> bool;
    fn read_link(&self, path: &Path) -> Option<PathBuf>;
    fn read_to_string(&self, path: &Path) -> Option<String>;
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
}

pub struct SystemHost;

impl System for SystemHost {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Option<String> {
        let mut command = Command::new(program);
        command.args(args);
        if let Some(dir) = cwd {
            command.current_dir(dir);
        }
        command
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn read_link(&self, path: &Path) -> Option<PathBuf> {
        std::fs::read_link(path).ok()
    }

    fn read_to_string(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
}

impl<S: System> Host for S {
    fn act_processes(&self) -> Vec<ActProcess> {
        let Some(output) = self.run("ps", &["-axo", "pid=,etime=,args="], None) else {
            return Vec::new();
        };
        parse_ps(&output, self.now())
            .into_iter()
            .filter_map(|(pid, started_at, args)| {
                let (cwd, stdout) = open_files(self, pid);
                Some(ActProcess {
                    pid,
                    args,
                    cwd: cwd?,
                    stdout,
                    started_at,
                })
            })
            .collect()
    }

    fn alive(&self, pid: u32) -> bool {
        self.run("ps", &["-p", &pid.to_string()], None).is_some()
    }

    fn containers(&self) -> Vec<Container> {
        let Some(names) = self.run(
            "docker",
            &[
                "ps",
                "-a",
                "--filter",
                "name=^act-",
                "--format",
                "{{.Names}}",
            ],
            None,
        ) else {
            return Vec::new();
        };
        let names: Vec<&str> = names.split_whitespace().collect();
        if names.is_empty() {
            return Vec::new();
        }
        let args: Vec<&str> = [
            "inspect",
            "--format",
            "{{.Name}}|{{.Created}}|{{.State.Running}}|{{range .Mounts}}{{.Destination}};{{end}}",
        ]
        .into_iter()
        .chain(names)
        .collect();
        self.run("docker", &args, None)
            .map(|output| parse_inspect(&output))
            .unwrap_or_default()
    }

    fn running_step(&self, container: &str) -> Option<u64> {
        self.run("docker", &["top", container, "-o", "pid,args"], None)
            .and_then(|output| parse_top_step(&output))
    }

    fn plan(&self, process: &ActProcess) -> Vec<PlannedJob> {
        let args: Vec<&str> = std::iter::once("-l")
            .chain(
                process
                    .args
                    .iter()
                    .skip(1)
                    .map(String::as_str)
                    .filter(|arg| !matches!(*arg, "--json" | "--rm" | "-q" | "--quiet")),
            )
            .collect();
        let program = process.args.first().map(String::as_str).unwrap_or("act");
        self.run(program, &args, Some(&process.cwd))
            .map(|output| plan::parse_list(&output))
            .unwrap_or_default()
    }

    fn read_file(&self, path: &Path) -> Option<String> {
        self.read_to_string(path)
    }
}

fn open_files(system: &impl System, pid: u32) -> (Option<PathBuf>, Option<PathBuf>) {
    let proc = PathBuf::from(format!("/proc/{pid}"));
    if system.exists(&proc) {
        return (
            system.read_link(&proc.join("cwd")),
            system.read_link(&proc.join("fd/1")),
        );
    }
    system
        .run(
            "lsof",
            &["-a", "-p", &pid.to_string(), "-d", "cwd,1", "-Fn"],
            None,
        )
        .map(|output| parse_lsof(&output))
        .unwrap_or((None, None))
}

pub fn parse_ps(output: &str, now: Timestamp) -> Vec<(u32, Timestamp, Vec<String>)> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let elapsed = parse_etime(fields.next()?)?;
            let args: Vec<String> = fields.map(String::from).collect();
            let program = Path::new(args.first()?).file_name()?.to_str()?;
            if program != "act" {
                return None;
            }
            let started = now
                .checked_sub(jiff::SignedDuration::from_secs(elapsed as i64))
                .ok()?;
            Some((pid, started, args))
        })
        .collect()
}

pub fn parse_etime(raw: &str) -> Option<u64> {
    let (days, clock) = match raw.split_once('-') {
        Some((days, clock)) => (days.parse::<u64>().ok()?, clock),
        None => (0, raw),
    };
    let parts: Vec<u64> = clock
        .split(':')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let (hours, minutes, seconds) = match parts.as_slice() {
        [minutes, seconds] => (0, *minutes, *seconds),
        [hours, minutes, seconds] => (*hours, *minutes, *seconds),
        _ => return None,
    };
    Some(days * 86_400 + hours * 3600 + minutes * 60 + seconds)
}

pub fn parse_lsof(output: &str) -> (Option<PathBuf>, Option<PathBuf>) {
    let mut cwd = None;
    let mut stdout = None;
    let mut fd = "";
    for line in output.lines() {
        if let Some(name) = line.strip_prefix('f') {
            fd = name;
        } else if let Some(path) = line.strip_prefix('n') {
            match fd {
                "cwd" => cwd = Some(PathBuf::from(path)),
                "1" => stdout = Some(PathBuf::from(path)),
                _ => {}
            }
        }
    }
    (cwd, stdout)
}

pub fn parse_inspect(output: &str) -> Vec<Container> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, '|');
            let name = fields.next()?.trim_start_matches('/').to_string();
            let created = fields.next()?.parse().ok()?;
            let running = fields.next()? == "true";
            let mounts = fields
                .next()
                .unwrap_or("")
                .split(';')
                .filter(|mount| !mount.is_empty())
                .map(PathBuf::from)
                .collect();
            Some(Container {
                name,
                created,
                running,
                mounts,
            })
        })
        .collect()
}

pub fn parse_top_step(output: &str) -> Option<u64> {
    output.lines().find_map(|line| {
        let (_, rest) = line.split_once("/var/run/act/workflow/")?;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}
