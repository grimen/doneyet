#![cfg(unix)]

use std::io::{Read, Write};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ACTIVE_RUN_PAGE: &str = r#"{"total_count":1,"workflow_runs":[{"id":2841,"run_number":2841,"name":"ci.yml","display_title":"build & test","head_branch":"main","head_sha":"abc","event":"push","status":"in_progress","conclusion":null,"actor":{"login":"jonas"},"html_url":"https://github.com/acme/api/actions/runs/2841","created_at":"2026-09-21T10:00:00Z","run_started_at":"2026-09-21T10:00:01Z","updated_at":"2026-09-21T10:00:30Z"}]}"#;

const FAILED_JOBS: &str = r#"{"total_count":1,"jobs":[{"id":2,"run_id":2841,"status":"completed","conclusion":"failure","name":"test (macos-latest)","started_at":"2026-09-21T10:01:31Z","completed_at":"2026-09-21T10:01:43Z","runner_name":"gh-runner-01","labels":["macos-latest"],"steps":[]}]}"#;

const WAIT: Duration = Duration::from_secs(20);

struct Terminal {
    child: Child,
    keyboard: std::fs::File,
    screen: Arc<Mutex<Vec<u8>>>,
}

impl Terminal {
    fn spawn(args: &[&str]) -> Self {
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).expect("open a pty");
        grantpt(&master).expect("grant the pty");
        unlockpt(&master).expect("unlock the pty");
        let name = ptsname(&master, Vec::new()).expect("pty name");
        let tty = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(name.to_str().expect("utf-8 pty name"))
            .expect("open the pty's terminal side");
        let mut command = std::process::Command::new(assert_cmd::cargo::cargo_bin("doneyet"));
        command
            .args(args)
            .stdin(Stdio::from(tty.try_clone().expect("tty for stdin")))
            .stdout(Stdio::from(tty.try_clone().expect("tty for stdout")))
            .stderr(Stdio::from(tty));
        let child = command.spawn().expect("spawn doneyet");
        drop(command);
        let keyboard = std::fs::File::from(master);
        let mut display = keyboard.try_clone().expect("pty reader");
        let screen = Arc::new(Mutex::new(Vec::new()));
        let sink = screen.clone();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(read) = display.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                sink.lock()
                    .expect("screen lock")
                    .extend_from_slice(&buffer[..read]);
            }
        });
        Self {
            child,
            keyboard,
            screen,
        }
    }

    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.screen.lock().expect("screen lock")).into_owned()
    }

    fn wait_for(&self, text: &str) {
        let deadline = Instant::now() + WAIT;
        while !self.screen().contains(text) {
            assert!(
                Instant::now() < deadline,
                "never saw {text:?} on screen:\n{}",
                self.screen()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn press(&mut self, key: &[u8]) {
        self.keyboard.write_all(key).expect("type a key");
        self.keyboard.flush().expect("flush the key");
    }

    fn exit_code(&mut self) -> Option<i32> {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.child.try_wait().expect("wait for doneyet") {
                return status.code();
            }
            assert!(
                Instant::now() < deadline,
                "doneyet did not exit:\n{}",
                self.screen()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn requests_to(server: &MockServer, route: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == route)
        .count()
}

async fn wait_for_more_requests(server: &MockServer, route: &str, before: usize) {
    let deadline = Instant::now() + WAIT;
    while requests_to(server, route).await <= before {
        assert!(Instant::now() < deadline, "no new request to {route}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn assert_raw_newlines(screen: &str) {
    let bytes = screen.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            assert!(
                index > 0 && bytes[index - 1] == b'\r',
                "bare newline at byte {index} in raw mode:\n{screen:?}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_in_a_terminal_answers_keys_and_quits_with_130() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs/2841/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(FAILED_JOBS))
        .mount(&server)
        .await;
    let log: String = (1..=12)
        .map(|line| format!("2026-09-21T10:01:{:02}Z log line {line:02}\n", 30 + line))
        .collect();
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/jobs/2/logs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(log))
        .mount(&server)
        .await;
    let uri = server.uri();
    let mut terminal = Terminal::spawn(&[
        "watch",
        "acme/api",
        "--interval",
        "600",
        "--no-color",
        "--width",
        "100",
        "--api-base",
        &uri,
    ]);
    let runs = "/repos/acme/api/actions/runs";
    let logs = "/repos/acme/api/actions/jobs/2/logs";

    terminal.wait_for("q quit · r refresh · l logs · e expand · g layout");
    terminal.wait_for("test (macos-latest)");
    assert_eq!(
        requests_to(&server, logs).await,
        0,
        "hidden logs are not fetched"
    );

    let before = requests_to(&server, runs).await;
    terminal.press(b"r");
    wait_for_more_requests(&server, runs, before).await;

    terminal.press(b"l");
    terminal.wait_for("log line 12");
    assert!(
        !terminal.screen().contains("log line 11"),
        "logs start at one line:\n{}",
        terminal.screen()
    );

    terminal.press(b"e");
    terminal.wait_for("log line 03");
    assert!(
        !terminal.screen().contains("log line 02"),
        "expanded logs show ten lines:\n{}",
        terminal.screen()
    );

    let before = requests_to(&server, runs).await;
    terminal.press(b"g");
    wait_for_more_requests(&server, runs, before).await;

    terminal.press(b"q");
    assert_eq!(terminal.exit_code(), Some(130), "{}", terminal.screen());
    assert_raw_newlines(&terminal.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn dash_in_a_terminal_refreshes_on_r_and_quits_on_esc() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/api/actions/runs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ACTIVE_RUN_PAGE))
        .mount(&server)
        .await;
    let uri = server.uri();
    let mut terminal = Terminal::spawn(&[
        "dash",
        "acme/api",
        "--interval",
        "600",
        "--no-color",
        "--width",
        "100",
        "--api-base",
        &uri,
    ]);
    let runs = "/repos/acme/api/actions/runs";

    terminal.wait_for("q quit · r refresh");
    terminal.wait_for("2841");
    assert!(
        !terminal.screen().contains("l logs"),
        "the board has no logs to toggle:\n{}",
        terminal.screen()
    );

    let before = requests_to(&server, runs).await;
    terminal.press(b"r");
    wait_for_more_requests(&server, runs, before).await;

    terminal.press(b"\x1b");
    assert_eq!(terminal.exit_code(), Some(130), "{}", terminal.screen());
    assert_raw_newlines(&terminal.screen());
}
