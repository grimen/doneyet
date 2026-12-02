use std::collections::HashMap;

use doneyet_core::model::{Annotation, Conclusion, Job, Phase, RepoRef, Step, WorkflowRun};
use doneyet_core::ports::ProviderError;
use jiff::Timestamp;
use serde::Deserialize;

use crate::plan::PlannedJob;

pub const RUN_ID: u64 = 1;

#[derive(Debug, Clone)]
pub struct RunInfo {
    pub repo: RepoRef,
    pub title: String,
    pub branch: Option<String>,
    pub sha: String,
    pub event: String,
    pub started_at: Timestamp,
}

#[derive(Debug)]
pub struct ActRun {
    info: RunInfo,
    plan_len: usize,
    jobs: Vec<JobState>,
    first_event_at: Option<Timestamp>,
    last_event_at: Option<Timestamp>,
    finished: bool,
    since: Option<Timestamp>,
    notes: Vec<String>,
}

const NOTES: usize = 5;

#[derive(Debug)]
struct JobState {
    key: String,
    workflow: String,
    job_id: String,
    name: String,
    planned: bool,
    order: (usize, usize),
    phase: Phase,
    started_at: Option<Timestamp>,
    completed_at: Option<Timestamp>,
    steps: Vec<StepState>,
    log: Vec<u8>,
    annotations: Vec<(Option<String>, Option<u64>, String)>,
}

#[derive(Debug)]
struct StepState {
    key: String,
    name: String,
    phase: Phase,
    started_at: Option<Timestamp>,
    completed_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize)]
struct Event {
    job: Option<String>,
    #[serde(rename = "jobID")]
    job_id: Option<String>,
    step: Option<String>,
    #[serde(rename = "stepID")]
    step_id: Option<Vec<String>>,
    #[serde(rename = "stepid")]
    step_id_lower: Option<Vec<String>>,
    stage: Option<String>,
    #[serde(rename = "stepResult")]
    step_result: Option<String>,
    #[serde(rename = "jobResult")]
    job_result: Option<String>,
    #[serde(default)]
    raw_output: bool,
    msg: Option<String>,
    command: Option<String>,
    #[serde(rename = "kvPairs")]
    kv_pairs: Option<HashMap<String, String>>,
    arg: Option<String>,
    time: Option<String>,
}

impl ActRun {
    pub fn new(info: RunInfo, plan: Vec<PlannedJob>) -> Self {
        let plan_len = plan.len();
        let jobs = plan
            .into_iter()
            .enumerate()
            .map(|(slot, planned)| JobState {
                key: planned.key(),
                workflow: planned.workflow,
                job_id: planned.job_id,
                name: planned.name,
                planned: true,
                order: (slot, 0),
                phase: Phase::Queued,
                started_at: None,
                completed_at: None,
                steps: Vec::new(),
                log: Vec::new(),
                annotations: Vec::new(),
            })
            .collect();
        Self {
            info,
            plan_len,
            jobs,
            first_event_at: None,
            last_event_at: None,
            finished: false,
            since: None,
            notes: Vec::new(),
        }
    }

    pub fn ignore_before(&mut self, at: Timestamp) {
        self.since = Some(at);
    }

    pub fn apply_line(&mut self, line: &str) -> bool {
        let line = line.trim();
        if line.is_empty() {
            return false;
        }
        if !line.starts_with('{') {
            if self.notes.len() == NOTES {
                self.notes.remove(0);
            }
            self.notes.push(line.to_string());
            return false;
        }
        let Ok(event) = serde_json::from_str::<Event>(line) else {
            return false;
        };
        let Some(key) = event
            .job
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        else {
            return false;
        };
        let at = event
            .time
            .as_deref()
            .and_then(|time| time.parse::<Timestamp>().ok())
            .or(self.last_event_at)
            .unwrap_or(self.info.started_at);
        if self.since.is_some_and(|since| at < since) {
            return false;
        }
        self.job_started(key, event.job_id.as_deref(), at);
        if let Some(result) = &event.job_result {
            self.job_finished(key, Conclusion::parse(result), at);
            return true;
        }
        if let Some(name) = &event.step {
            let ids = event
                .step_id
                .as_ref()
                .or(event.step_id_lower.as_ref())
                .map(|ids| ids.join("/"))
                .unwrap_or_default();
            let stage = event.stage.clone().unwrap_or_default();
            let step_key = format!("{stage}:{ids}:{name}");
            let display = match stage.as_str() {
                "Pre" | "Post" => format!("{stage} {name}"),
                _ => name.clone(),
            };
            self.step_seen(key, &step_key, &display, at);
            if let Some(result) = &event.step_result {
                self.step_finished(key, &step_key, Conclusion::parse(result), at);
            }
        }
        let index = self.job_index(key, event.job_id.as_deref());
        let job = &mut self.jobs[index];
        if event.raw_output
            && let Some(output) = &event.msg
        {
            job.log.extend_from_slice(output.as_bytes());
        }
        if let Some(command) = &event.command
            && matches!(command.as_str(), "error" | "warning" | "notice")
        {
            let pairs = event.kv_pairs.clone().unwrap_or_default();
            job.annotations.push((
                pairs.get("file").cloned(),
                pairs.get("line").and_then(|line| line.parse().ok()),
                event.arg.clone().unwrap_or_default().trim().to_string(),
            ));
        }
        true
    }

    fn touch(&mut self, at: Timestamp) {
        self.first_event_at.get_or_insert(at);
        self.last_event_at = Some(self.last_event_at.map_or(at, |last| last.max(at)));
    }

    pub fn job_started(&mut self, key: &str, job_id: Option<&str>, at: Timestamp) {
        self.touch(at);
        let index = self.job_index(key, job_id);
        let job = &mut self.jobs[index];
        if job.phase == Phase::Queued {
            job.phase = Phase::InProgress;
            job.started_at = Some(at);
        }
    }

    pub fn job_finished(&mut self, key: &str, conclusion: Conclusion, at: Timestamp) {
        self.touch(at);
        let index = self.job_index(key, None);
        let job = &mut self.jobs[index];
        for step in &mut job.steps {
            if step.phase == Phase::InProgress {
                step.phase = Phase::Done(conclusion.clone());
                step.completed_at = Some(at);
            }
        }
        job.started_at.get_or_insert(at);
        job.phase = Phase::Done(conclusion);
        job.completed_at = Some(at);
    }

    pub fn step_seen(&mut self, key: &str, step_key: &str, name: &str, at: Timestamp) {
        self.touch(at);
        let index = self.job_index(key, None);
        let job = &mut self.jobs[index];
        if !job.steps.iter().any(|step| step.key == step_key) {
            job.steps.push(StepState {
                key: step_key.to_string(),
                name: name.to_string(),
                phase: Phase::InProgress,
                started_at: Some(at),
                completed_at: None,
            });
        }
    }

    pub fn step_finished(
        &mut self,
        key: &str,
        step_key: &str,
        conclusion: Conclusion,
        at: Timestamp,
    ) {
        self.touch(at);
        let index = self.job_index(key, None);
        if let Some(step) = self.jobs[index]
            .steps
            .iter_mut()
            .find(|step| step.key == step_key)
        {
            step.phase = Phase::Done(conclusion);
            step.completed_at = Some(at);
        }
    }

    pub fn job_phase(&self, key: &str) -> Option<&Phase> {
        self.jobs
            .iter()
            .find(|job| job.key == key)
            .map(|job| &job.phase)
    }

    fn job_index(&mut self, key: &str, job_id: Option<&str>) -> usize {
        if let Some(index) = self.jobs.iter().position(|job| job.key == key) {
            return index;
        }
        let (workflow, name) = key.split_once('/').unwrap_or(("", key));
        let sibling = job_id.and_then(|job_id| {
            self.jobs
                .iter()
                .find(|job| job.planned && job.workflow == workflow && job.job_id == job_id)
        });
        let order = match sibling {
            Some(planned) => {
                let slot = planned.order.0;
                let seq = self.jobs.iter().filter(|job| job.order.0 == slot).count();
                (slot, seq)
            }
            None => {
                let unplanned = self.jobs.iter().filter(|job| !job.planned).count();
                (self.plan_len + unplanned, 0)
            }
        };
        self.jobs.push(JobState {
            key: key.to_string(),
            workflow: workflow.to_string(),
            job_id: job_id.unwrap_or(name).to_string(),
            name: name.to_string(),
            planned: false,
            order,
            phase: Phase::Queued,
            started_at: None,
            completed_at: None,
            steps: Vec::new(),
            log: Vec::new(),
            annotations: Vec::new(),
        });
        self.jobs.len() - 1
    }

    pub fn finish(&mut self) {
        let at = self.last_event_at;
        for job in &mut self.jobs {
            match job.phase {
                Phase::Queued => job.phase = Phase::Done(Conclusion::Skipped),
                Phase::InProgress => {
                    job.phase = Phase::Done(Conclusion::Cancelled);
                    job.completed_at = at;
                }
                _ => {}
            }
            for step in &mut job.steps {
                if step.phase == Phase::InProgress {
                    step.phase = Phase::Done(Conclusion::Cancelled);
                    step.completed_at = at;
                }
            }
        }
        self.finished = true;
    }

    pub fn run(&self) -> Result<WorkflowRun, ProviderError> {
        let started = self.first_event_at.is_some();
        let phase = match (self.finished, started) {
            (false, false) => Phase::Queued,
            (false, true) => Phase::InProgress,
            (true, false) => {
                let printed = if self.notes.is_empty() {
                    String::new()
                } else {
                    format!(": {}", self.notes.join(" / "))
                };
                return Err(ProviderError::Other(format!(
                    "act ended without running any job{printed}"
                )));
            }
            (true, true) => {
                let phases = || self.jobs.iter().map(|job| &job.phase);
                if phases().any(Phase::is_failed) {
                    Phase::Done(Conclusion::Failure)
                } else if phases().any(|phase| *phase == Phase::Done(Conclusion::Cancelled)) {
                    Phase::Done(Conclusion::Cancelled)
                } else if phases().any(|phase| *phase == Phase::Done(Conclusion::Neutral)) {
                    Phase::Done(Conclusion::Neutral)
                } else {
                    Phase::Done(Conclusion::Success)
                }
            }
        };
        let mut workflows: Vec<&str> = Vec::new();
        for job in &self.jobs {
            if !job.workflow.is_empty() && !workflows.contains(&job.workflow.as_str()) {
                workflows.push(&job.workflow);
            }
        }
        Ok(WorkflowRun {
            id: RUN_ID,
            run_number: 1,
            name: if workflows.is_empty() {
                "act".to_string()
            } else {
                workflows.join(", ")
            },
            display_title: self.info.title.clone(),
            head_branch: self.info.branch.clone(),
            head_sha: self.info.sha.clone(),
            event: self.info.event.clone(),
            phase,
            actor: "act".to_string(),
            html_url: String::new(),
            created_at: self.info.started_at,
            run_started_at: self.first_event_at,
            updated_at: self.last_event_at.unwrap_or(self.info.started_at),
        })
    }

    pub fn jobs(&self) -> Vec<Job> {
        let mut visible: Vec<(usize, &JobState)> = self
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, job)| !self.replaced(job))
            .collect();
        visible.sort_by_key(|(_, job)| job.order);
        visible
            .into_iter()
            .map(|(index, job)| Job {
                id: job_id_of(index),
                run_id: RUN_ID,
                name: job.name.clone(),
                phase: job.phase.clone(),
                started_at: job.started_at,
                completed_at: job.completed_at,
                runner_name: Some("act".to_string()),
                labels: Vec::new(),
                steps: job
                    .steps
                    .iter()
                    .enumerate()
                    .map(|(number, step)| Step {
                        number: number as u64 + 1,
                        name: step.name.clone(),
                        phase: step.phase.clone(),
                        started_at: step.started_at,
                        completed_at: step.completed_at,
                    })
                    .collect(),
            })
            .collect()
    }

    fn replaced(&self, job: &JobState) -> bool {
        job.planned
            && job.started_at.is_none()
            && self
                .jobs
                .iter()
                .any(|other| !other.planned && other.order.0 == job.order.0)
    }

    fn job(&self, job_id: u64) -> Option<&JobState> {
        let index = usize::try_from(job_id.checked_sub(1)?).ok()?;
        self.jobs.get(index)
    }

    pub fn log(&self, job_id: u64) -> Option<&[u8]> {
        self.job(job_id).map(|job| job.log.as_slice())
    }

    pub fn has_job(&self, job_id: u64) -> bool {
        self.job(job_id).is_some()
    }

    pub fn annotations(&self, job_id: u64) -> Vec<Annotation> {
        self.job(job_id)
            .map(|job| {
                job.annotations
                    .iter()
                    .map(|(path, line, message)| Annotation {
                        job_id,
                        path: path.clone(),
                        start_line: *line,
                        message: message.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn repo(&self) -> &RepoRef {
        &self.info.repo
    }
}

fn job_id_of(index: usize) -> u64 {
    index as u64 + 1
}
