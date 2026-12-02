use doneyet_core::graph::{GraphNode, JobGraph};
use doneyet_workflow::WorkflowJob;

use crate::host::{ActProcess, Host};
use crate::plan::PlannedJob;

pub fn workflow_graph(
    host: &dyn Host,
    process: &ActProcess,
    planned: &[PlannedJob],
) -> Option<JobGraph> {
    let mut files: Vec<&str> = Vec::new();
    for job in planned {
        if !files.contains(&job.file.as_str()) {
            files.push(&job.file);
        }
    }
    if files.is_empty() {
        return None;
    }
    let prefixed = files.len() > 1;
    let mut nodes = Vec::new();
    for file in files {
        let path = process.workflow_file(file);
        let Some(text) = host.read_file(&path) else {
            tracing::warn!(path = %path.display(), "cannot read the act workflow file; showing jobs without a graph");
            return None;
        };
        let workflow = match doneyet_workflow::parse_workflow(&text) {
            Ok(workflow) => workflow,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "cannot parse the act workflow file; showing jobs without a graph");
                return None;
            }
        };
        let runs: Vec<&str> = planned
            .iter()
            .filter(|job| job.file == file)
            .map(|job| job.job_id.as_str())
            .collect();
        let key = |job: &str| {
            if prefixed {
                format!("{file}/{job}")
            } else {
                job.to_string()
            }
        };
        nodes.extend(
            workflow
                .jobs
                .iter()
                .filter(|job| runs.contains(&job.key.as_str()))
                .map(|job| GraphNode {
                    key: key(&job.key),
                    name: act_name(job),
                    needs: job
                        .needs
                        .iter()
                        .filter(|need| runs.contains(&need.as_str()))
                        .map(|need| key(need))
                        .collect(),
                }),
        );
    }
    Some(JobGraph { nodes })
}

fn act_name(job: &WorkflowJob) -> String {
    if job.matrix && !job.name.contains("${{") {
        format!("{}-${{{{ matrix }}}}", job.name)
    } else {
        job.name.clone()
    }
}
