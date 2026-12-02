use std::io::Write;

use doneyet_app::BoardSink;
use doneyet_core::model::RunsPage;
use doneyet_core::ports::RenderError;

pub struct DashJsonSink<W: Write + Send> {
    out: W,
}

impl<W: Write + Send> DashJsonSink<W> {
    pub fn new(out: W) -> Self {
        Self { out }
    }
}

impl<W: Write + Send> BoardSink for DashJsonSink<W> {
    fn render_page(&mut self, page: &RunsPage) -> Result<(), RenderError> {
        doneyet_ux::record::write_page_line(&mut self.out, page)
            .map_err(|error| RenderError(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doneyet_core::model::{Phase, WorkflowRun};

    fn sample_page() -> RunsPage {
        let run = WorkflowRun {
            id: 2841,
            run_number: 2841,
            name: "ci.yml".to_string(),
            display_title: "build & test".to_string(),
            head_branch: Some("main".to_string()),
            head_sha: "abc".to_string(),
            event: "push".to_string(),
            phase: Phase::InProgress,
            actor: "jonas".to_string(),
            html_url: "https://github.com/acme/api/actions/runs/2841".to_string(),
            created_at: "2026-09-21T10:00:00Z".parse().unwrap(),
            run_started_at: Some("2026-09-21T10:00:01Z".parse().unwrap()),
            updated_at: "2026-09-21T10:00:30Z".parse().unwrap(),
        };
        RunsPage {
            total_count: 1,
            runs: vec![run],
        }
    }

    #[test]
    fn writes_one_page_line() {
        let mut sink = DashJsonSink::new(Vec::new());
        sink.render_page(&sample_page()).expect("render succeeds");
        let output = String::from_utf8(sink.out).expect("utf8");
        assert!(output.ends_with('\n'), "{output}");
        assert_eq!(output.lines().count(), 1, "{output}");
        let value: serde_json::Value = serde_json::from_str(output.trim_end()).expect("parses");
        assert_eq!(value["v"], 1, "{value}");
        assert_eq!(value["kind"], "page", "{value}");
        assert!(
            value["ts"]
                .as_u64()
                .is_some_and(|ts| ts > 1_000_000_000_000),
            "ts must be epoch millis like watch records: {value}"
        );
        assert_eq!(value["page"]["total_count"], 1, "{value}");
        assert_eq!(value["page"]["runs"][0]["id"], 2841, "{value}");
        assert_eq!(value["page"]["runs"][0]["phase"], "InProgress", "{value}");
    }

    #[test]
    fn write_failure_maps_to_render_error() {
        let mut sink = DashJsonSink::new(std::io::Cursor::new([0u8; 0]));
        let error = sink
            .render_page(&sample_page())
            .expect_err("write must fail");
        assert!(
            error.0.contains("failed to write whole buffer"),
            "{error:?}"
        );
    }
}
