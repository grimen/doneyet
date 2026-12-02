use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use doneyet_core::model::{Phase, WorkflowRun};
use doneyet_core::ports::{GraphSource, LogChunk, LogSource, ProviderError};
use jiff::Timestamp;

fn ready<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the default port methods never wait"),
    }
}

struct WholeLog(&'static str);

#[async_trait::async_trait]
impl LogSource for WholeLog {
    async fn job_logs(&self, _job_id: u64) -> Result<Vec<u8>, ProviderError> {
        Ok(self.0.as_bytes().to_vec())
    }
}

impl GraphSource for WholeLog {}

fn run() -> WorkflowRun {
    let at = "2026-09-21T10:00:00Z".parse::<Timestamp>().unwrap();
    WorkflowRun {
        id: 1,
        run_number: 1,
        name: "ci.yml".to_string(),
        display_title: "build".to_string(),
        head_branch: None,
        head_sha: "abc123".to_string(),
        event: "push".to_string(),
        phase: Phase::Queued,
        actor: "jonas".to_string(),
        html_url: "https://example.test/runs/1".to_string(),
        created_at: at,
        run_started_at: None,
        updated_at: at,
    }
}

#[test]
fn default_log_range_slices_the_whole_log_from_the_offset() {
    let source = WholeLog("hello\nworld\n");
    let chunk = ready(source.job_logs_from(7, 6)).expect("chunk");
    assert_eq!(
        chunk,
        LogChunk {
            bytes: b"world\n".to_vec(),
            next_offset: 12,
        }
    );
}

#[test]
fn default_log_range_past_the_end_is_empty() {
    let source = WholeLog("short\n");
    let chunk = ready(source.job_logs_from(7, 100)).expect("chunk");
    assert_eq!(
        chunk,
        LogChunk {
            bytes: Vec::new(),
            next_offset: 6,
        }
    );
}

#[test]
fn default_graph_source_reports_no_graph() {
    let graph = ready(WholeLog("").job_graph(&run())).expect("graph");
    assert_eq!(graph, None);
}

#[test]
fn a_provider_serves_logs_while_jobs_run_unless_it_says_otherwise() {
    assert!(WholeLog("").logs_while_running());
}
