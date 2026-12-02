use super::BuiltinLayout;
use crate::layout::{JobLayout, JobView, Row};

pub const BUILTIN: BuiltinLayout = BuiltinLayout {
    name: "stages",
    layout: &Stages,
};

pub struct Stages;

impl JobLayout for Stages {
    fn name(&self) -> &'static str {
        BUILTIN.name
    }

    fn about(&self) -> &'static str {
        "jobs grouped by stage; blocked jobs say what they wait for"
    }

    fn draw(&self, view: &JobView) -> Vec<String> {
        let mut rows = Vec::new();
        for (index, stage) in view.stages().iter().enumerate() {
            if index > 0 {
                rows.push(Row::gap());
            }
            for slot in stage {
                let job = view.job(slot);
                let blocked = job.started_at.is_none() && !job.phase.is_terminal();
                let note = slot.node.filter(|_| blocked).and_then(|node| {
                    let waiting: Vec<String> = node
                        .needs
                        .iter()
                        .filter(|need| !view.node_done(need))
                        .filter_map(|need| view.graph().and_then(|graph| graph.node(need)))
                        .map(|need| need.name.clone())
                        .collect();
                    (!waiting.is_empty()).then(|| format!("waits for {}", waiting.join(", ")))
                });
                rows.push(Row::job(job, note));
            }
        }
        let mut lines = vec![view.header()];
        lines.extend(view.tree(&rows));
        lines.push(view.status());
        lines
    }
}
