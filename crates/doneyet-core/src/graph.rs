use serde::{Deserialize, Serialize};

use crate::model::Job;

/// Which job of a run waits for which, as the pipeline definition declares it
/// (GitHub's `needs:`). Optional: a provider that can't tell returns none and
/// jobs are shown as one flat list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct JobGraph {
    /// In the order the definition lists them.
    pub nodes: Vec<GraphNode>,
}

/// One job of the definition. A node can stand for several jobs of a run (a
/// matrix, a reusable workflow) or for none yet (a job still blocked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphNode {
    /// Unique id in the definition (GitHub's job key).
    pub key: String,
    /// The name jobs of the run carry: the job's `name`, or its key. May hold
    /// `${{ … }}` expressions, which match any text.
    pub name: String,
    /// Keys of the nodes this one waits for.
    #[serde(default)]
    pub needs: Vec<String>,
}

/// A place in the arranged view: a job of the run, the node it belongs to,
/// or a node whose jobs don't exist yet (`job` is `None`).
#[derive(Debug, Clone, Copy)]
pub struct Slot<'a> {
    pub job: Option<&'a Job>,
    pub node: Option<&'a GraphNode>,
}

impl JobGraph {
    pub fn node(&self, key: &str) -> Option<&GraphNode> {
        self.nodes.iter().find(|node| node.key == key)
    }

    pub fn node_for(&self, job_name: &str) -> Option<&GraphNode> {
        self.nodes
            .iter()
            .find(|node| node.name == job_name)
            .or_else(|| self.nodes.iter().find(|node| node.key == job_name))
            .or_else(|| {
                self.nodes
                    .iter()
                    .find(|node| name_matches(&node.name, job_name))
            })
    }

    pub fn need_names(&self, node: &GraphNode) -> Vec<String> {
        node.needs
            .iter()
            .filter_map(|key| self.node(key))
            .map(|need| need.name.clone())
            .collect()
    }

    pub fn stage_of(&self, key: &str) -> Option<usize> {
        self.node(key).map(|node| self.level(node, &mut Vec::new()))
    }

    pub fn stages(&self) -> Vec<Vec<&GraphNode>> {
        let mut stages: Vec<Vec<&GraphNode>> = Vec::new();
        for node in &self.nodes {
            let level = self.level(node, &mut Vec::new());
            if stages.len() <= level {
                stages.resize_with(level + 1, Vec::new);
            }
            stages[level].push(node);
        }
        stages.retain(|stage| !stage.is_empty());
        stages
    }

    fn level(&self, node: &GraphNode, visiting: &mut Vec<String>) -> usize {
        if visiting.contains(&node.key) {
            return 0;
        }
        visiting.push(node.key.clone());
        let level = node
            .needs
            .iter()
            .filter_map(|need| self.node(need))
            .map(|need| self.level(need, visiting) + 1)
            .max()
            .unwrap_or(0);
        visiting.pop();
        level
    }
}

/// Groups jobs into stages: jobs in one stage can run side by side, and each
/// stage waits for an earlier one. Nodes without jobs yet keep their place;
/// jobs no node claims join the first stage. Without a graph every job is one
/// stage, in the order given.
pub fn arrange<'a>(graph: Option<&'a JobGraph>, jobs: &'a [Job]) -> Vec<Vec<Slot<'a>>> {
    let Some(graph) = graph.filter(|graph| !graph.nodes.is_empty()) else {
        return vec![
            jobs.iter()
                .map(|job| Slot {
                    job: Some(job),
                    node: None,
                })
                .collect(),
        ];
    };
    let owners: Vec<Option<&GraphNode>> =
        jobs.iter().map(|job| graph.node_for(&job.name)).collect();
    let mut stages: Vec<Vec<Slot<'a>>> = graph
        .stages()
        .into_iter()
        .map(|stage| {
            stage
                .into_iter()
                .flat_map(|node| {
                    let mine: Vec<Slot<'a>> = jobs
                        .iter()
                        .zip(&owners)
                        .filter(|(_, owner)| owner.is_some_and(|owner| owner.key == node.key))
                        .map(|(job, _)| Slot {
                            job: Some(job),
                            node: Some(node),
                        })
                        .collect();
                    if mine.is_empty() {
                        vec![Slot {
                            job: None,
                            node: Some(node),
                        }]
                    } else {
                        mine
                    }
                })
                .collect()
        })
        .collect();
    let strays = jobs
        .iter()
        .zip(&owners)
        .filter(|(_, owner)| owner.is_none())
        .map(|(job, _)| Slot {
            job: Some(job),
            node: None,
        });
    if let Some(first) = stages.first_mut() {
        first.extend(strays);
    }
    stages
}

fn name_matches(pattern: &str, name: &str) -> bool {
    if pattern.contains("${{") {
        return template_matches(pattern, name);
    }
    name.strip_prefix(pattern)
        .is_some_and(|rest| rest.starts_with(" (") || rest.starts_with(" / "))
}

fn template_matches(pattern: &str, name: &str) -> bool {
    let mut literals = Vec::new();
    let mut rest = pattern;
    while let Some(start) = rest.find("${{") {
        literals.push(&rest[..start]);
        rest = rest[start..]
            .find("}}")
            .map_or("", |end| &rest[start + end + 2..]);
    }
    literals.push(rest);
    let (first, last) = (literals[0], literals[literals.len() - 1]);
    let Some(mut remaining) = name.strip_prefix(first) else {
        return false;
    };
    for literal in &literals[1..literals.len() - 1] {
        match remaining.find(literal) {
            Some(at) if !literal.is_empty() => remaining = &remaining[at + literal.len()..],
            Some(_) => {}
            None => return false,
        }
    }
    remaining.len() > last.len() && remaining.ends_with(last)
}
