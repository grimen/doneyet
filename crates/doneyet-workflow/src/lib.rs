use doneyet_core::graph::{GraphNode, JobGraph};
use yaml_rust2::{Yaml, YamlLoader};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    pub jobs: Vec<WorkflowJob>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowJob {
    pub key: String,
    pub name: String,
    pub needs: Vec<String>,
    pub matrix: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkflowError {
    #[error("invalid workflow YAML: {0}")]
    Yaml(String),
    #[error("workflow has no jobs mapping")]
    NoJobs,
}

pub fn parse(yaml: &str) -> Result<JobGraph, WorkflowError> {
    parse_workflow(yaml).map(|workflow| workflow.graph())
}

pub fn parse_workflow(yaml: &str) -> Result<Workflow, WorkflowError> {
    let documents =
        YamlLoader::load_from_str(yaml).map_err(|error| WorkflowError::Yaml(error.to_string()))?;
    let Some(Yaml::Hash(jobs)) = documents.first().map(|document| &document["jobs"]) else {
        return Err(WorkflowError::NoJobs);
    };
    let keys: Vec<&str> = jobs.keys().filter_map(Yaml::as_str).collect();
    let jobs = jobs
        .iter()
        .filter_map(|(key, job)| {
            let key = key.as_str()?;
            Some(WorkflowJob {
                key: key.to_string(),
                name: job["name"].as_str().unwrap_or(key).to_string(),
                needs: needs(&job["needs"])
                    .into_iter()
                    .filter(|need| keys.contains(need))
                    .map(String::from)
                    .collect(),
                matrix: runs_more_than_once(&job["strategy"]["matrix"]),
            })
        })
        .collect();
    Ok(Workflow { jobs })
}

impl Workflow {
    pub fn graph(&self) -> JobGraph {
        JobGraph {
            nodes: self
                .jobs
                .iter()
                .map(|job| GraphNode {
                    key: job.key.clone(),
                    name: job.name.clone(),
                    needs: job.needs.clone(),
                })
                .collect(),
        }
    }
}

fn needs(value: &Yaml) -> Vec<&str> {
    match value {
        Yaml::String(need) => vec![need.as_str()],
        Yaml::Array(needs) => needs.iter().filter_map(Yaml::as_str).collect(),
        _ => Vec::new(),
    }
}

fn runs_more_than_once(matrix: &Yaml) -> bool {
    match matrix {
        Yaml::BadValue | Yaml::Null => false,
        Yaml::Hash(dimensions) => {
            let mut combinations = 1;
            let mut include = None;
            for (key, values) in dimensions {
                match (key.as_str(), values) {
                    (Some("include"), Yaml::Array(entries)) => include = Some(entries.len()),
                    (Some("include" | "exclude"), _) => return true,
                    (Some(_), Yaml::Array(values)) => combinations *= values.len(),
                    _ => return true,
                }
            }
            match include {
                Some(entries) if dimensions.len() == 1 => entries > 1,
                Some(_) => true,
                None => combinations > 1,
            }
        }
        _ => true,
    }
}
