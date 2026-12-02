use std::path::{Path, PathBuf};

use assert_cmd::Command;

fn doneyet() -> Command {
    let mut command = Command::cargo_bin("doneyet").expect("binary");
    command
        .env_remove("DONEYET_CONFIG")
        .env_remove("DONEYET_PROVIDER")
        .env(
            "HOME",
            std::env::temp_dir().join("doneyet-act-no-config-home"),
        );
    command
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../providers/act/fixtures")
        .join(name)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("doneyet-cli-act-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

#[test]
fn an_act_stream_file_is_detected_and_watched() {
    let output = doneyet()
        .args(["watch", "--no-color", "--width", "80"])
        .arg(fixture("fail.jsonl"))
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("├─ ● build"), "{stdout}");
    assert!(stdout.contains("✖ Unit tests"), "{stdout}");
    assert!(
        stdout.contains("src/lib.rs:42 assertion failed"),
        "{stdout}"
    );
}

#[test]
fn a_passing_stream_exits_zero() {
    let output = doneyet()
        .args(["watch", "--no-color"])
        .arg(fixture("pass.jsonl"))
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn stdin_is_an_act_stream() {
    let output = doneyet()
        .args(["watch", "--no-color", "-"])
        .write_stdin(std::fs::read(fixture("fail.jsonl")).expect("fixture"))
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn json_format_works_for_act_too() {
    let output = doneyet()
        .args(["watch", "--format", "json"])
        .arg(fixture("fail.jsonl"))
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let last: serde_json::Value =
        serde_json::from_str(stdout.lines().last().expect("records")).expect("json line");
    assert_eq!(last["v"], 1, "{last}");
}

#[test]
fn an_empty_stream_given_to_act_is_an_error() {
    let empty = scratch("empty").join("empty.jsonl");
    std::fs::write(&empty, "").unwrap();
    let output = doneyet()
        .args(["watch", "--no-color", "--provider", "act"])
        .arg(&empty)
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("act ended without running any job"),
        "{stderr}"
    );
}

#[test]
fn choosing_act_for_a_directory_waits_for_act_to_start() {
    let dir = scratch("wait");
    let output = doneyet()
        .args(["watch", "--no-color", "--provider", "act", "--timeout", "1"])
        .arg(&dir)
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("waiting for act to start in"), "{stderr}");
}

#[test]
fn github_only_flags_are_refused_for_act() {
    let output = doneyet()
        .args(["watch", "--commit", "abc123"])
        .arg(fixture("fail.jsonl"))
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--commit isn't available for act runs"),
        "{stderr}"
    );
}

#[test]
fn rerun_is_refused_for_act() {
    let output = doneyet()
        .args(["rerun", "1", "--repo"])
        .arg(fixture("fail.jsonl"))
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("rerun isn't available for act runs"),
        "{stderr}"
    );
}

#[test]
fn a_directory_nobody_claims_explains_itself() {
    let dir = scratch("nobody");
    let output = doneyet().args(["watch"]).arg(&dir).output().expect("run");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--provider"), "{stderr}");
}

#[test]
fn providers_lists_the_registry() {
    let output = doneyet().arg("providers").output().expect("run");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let names: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(names, ["act", "github"], "{stdout}");
}

#[test]
fn the_act_command_is_gone() {
    let output = doneyet().args(["act"]).output().expect("run");
    assert!(!output.status.success(), "{output:?}");
}

#[test]
fn logs_show_act_output() {
    let output = doneyet()
        .args(["watch", "--no-color", "--width", "100", "--logs", "5"])
        .arg(fixture("fail.jsonl"))
        .output()
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("PASS tests::one"),
        "the failed job keeps its log tail: {stdout}"
    );
}

#[test]
fn outside_a_git_checkout_the_run_is_named_after_the_directory() {
    let dir = scratch("unnamed");
    let output = doneyet()
        .current_dir(&dir)
        .args(["watch", "--no-color"])
        .arg(fixture("pass.jsonl"))
        .output()
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let name = dir.file_name().unwrap().to_string_lossy();
    assert!(stdout.starts_with(&format!("local/{name} ")), "{stdout}");
}

#[test]
fn a_run_read_from_the_filesystem_root_gets_a_placeholder_name() {
    let output = doneyet()
        .current_dir("/")
        .args(["watch", "--no-color"])
        .arg(fixture("pass.jsonl"))
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.starts_with("local/repo "), "{stdout}");
}

#[test]
fn listing_runs_needs_act_to_be_running() {
    let dir = scratch("idle-runs");
    let output = doneyet()
        .args(["runs", "--provider", "act"])
        .arg(&dir)
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no act run is going on in"), "{stderr}");
}

#[test]
fn branch_and_run_id_are_refused_for_act() {
    for (flag, value) in [("--branch", "main"), ("--run-id", "7")] {
        let output = doneyet()
            .args(["watch", flag, value])
            .arg(fixture("fail.jsonl"))
            .output()
            .expect("run");
        assert_eq!(output.status.code(), Some(4), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!("{flag} isn't available for act runs")),
            "{stderr}"
        );
    }
}

#[test]
fn github_cannot_read_stdin() {
    let output = doneyet()
        .args(["watch", "--provider", "github", "-"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("GitHub runs come from"), "{stderr}");
}

#[test]
fn help_describes_every_kind_of_target() {
    for command in [
        vec!["watch"],
        vec!["runs"],
        vec!["dash"],
        vec!["run"],
        vec!["rerun"],
        vec!["cancel"],
    ] {
        let output = doneyet()
            .args(&command)
            .arg("--help")
            .output()
            .expect("run");
        let help = String::from_utf8_lossy(&output.stdout);
        for kind in ["OWNER/NAME", "URL", "directory", "act --json", "provider"] {
            assert!(help.contains(kind), "{command:?} help lacks {kind}: {help}");
        }
    }
}

#[test]
fn no_color_wins_over_forced_color() {
    let colored = |extra: &[(&str, &str)]| {
        let mut command = doneyet();
        command.env("CLICOLOR_FORCE", "1").env_remove("NO_COLOR");
        for (key, value) in extra {
            command.env(key, value);
        }
        let output = command
            .arg("watch")
            .arg(fixture("pass.jsonl"))
            .output()
            .expect("run");
        String::from_utf8_lossy(&output.stdout).contains("\u{1b}[3")
    };
    assert!(colored(&[]), "CLICOLOR_FORCE colors a pipe");
    assert!(!colored(&[("NO_COLOR", "1")]), "NO_COLOR beats it");
}

#[cfg(unix)]
#[test]
fn an_unreadable_stream_file_is_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let file = scratch("unreadable").join("run.jsonl");
    std::fs::write(
        &file,
        std::fs::read(fixture("pass.jsonl")).expect("fixture"),
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&file).is_ok() {
        return;
    }
    let output = doneyet()
        .args(["watch", "--no-color", "--provider", "act"])
        .arg(&file)
        .output()
        .expect("run");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot read act stream"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn a_running_act_without_json_is_followed_through_docker() {
    let root = scratch("running");
    let project = root.join("project");
    let elsewhere = root.join("elsewhere");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    let act = root.join("act");
    std::fs::copy(assert_cmd::cargo::cargo_bin("doneyet"), &act).expect("fake act");
    let running = std::process::Command::new(&act)
        .current_dir(&project)
        .args(["watch", "--provider", "act", "--timeout", "4"])
        .arg(&elsewhere)
        .env("HOME", &root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("start the fake act");
    let reaper = std::thread::spawn(move || {
        let mut running = running;
        running.wait()
    });
    std::thread::sleep(std::time::Duration::from_millis(500));
    let output = doneyet()
        .args(["watch", "--no-color"])
        .arg(&project)
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .expect("run");
    let finished = reaper.join().expect("reaper").expect("fake act ran");
    assert_eq!(finished.code(), Some(2), "the fake act timed out by itself");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("coarse view from Docker"), "{output:?}");
    assert!(!stderr.contains("waiting for act to start"), "{stderr}");
    assert!(
        stderr.contains("act ended without running any job"),
        "no containers and no planned jobs: {stderr}"
    );
    assert_eq!(output.status.code(), Some(4), "{output:?}");
}

#[cfg(unix)]
#[test]
fn waiting_for_act_without_a_timeout_ends_on_ctrl_c() {
    use std::io::{BufRead, BufReader};
    let dir = scratch("wait-forever");
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("doneyet"))
        .args(["watch", "--no-color", "--provider", "act"])
        .arg(&dir)
        .env_remove("DONEYET_CONFIG")
        .env("HOME", &dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn doneyet");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr"));
    let mut line = String::new();
    stderr.read_line(&mut line).expect("read stderr");
    assert!(line.contains("waiting for act to start in"), "{line}");
    let sent = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("kill");
    assert!(sent.success());
    let status = child.wait().expect("wait");
    assert_eq!(status.code(), Some(130), "{status:?}");
}
