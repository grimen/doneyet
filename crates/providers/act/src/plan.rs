#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedJob {
    pub stage: u32,
    pub job_id: String,
    pub name: String,
    pub workflow: String,
    pub file: String,
    pub events: Vec<String>,
}

impl PlannedJob {
    pub fn key(&self) -> String {
        format!("{}/{}", self.workflow, self.name)
    }
}

const COLUMNS: [&str; 6] = [
    "Stage",
    "Job ID",
    "Job name",
    "Workflow name",
    "Workflow file",
    "Events",
];

pub fn parse_list(text: &str) -> Vec<PlannedJob> {
    let mut lines = text.lines();
    let Some(starts) = lines.by_ref().find_map(header_columns) else {
        return Vec::new();
    };
    lines
        .filter_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            let cell = |index: usize| -> String {
                let start = starts[index].min(chars.len());
                let end = starts
                    .get(index + 1)
                    .copied()
                    .unwrap_or(chars.len())
                    .min(chars.len());
                chars[start..end]
                    .iter()
                    .collect::<String>()
                    .trim()
                    .to_string()
            };
            let stage = cell(0).parse().ok()?;
            let job_id = cell(1);
            if job_id.is_empty() {
                return None;
            }
            Some(PlannedJob {
                stage,
                job_id,
                name: cell(2),
                workflow: cell(3),
                file: cell(4),
                events: cell(5)
                    .split(',')
                    .map(str::trim)
                    .filter(|event| !event.is_empty())
                    .map(String::from)
                    .collect(),
            })
        })
        .collect()
}

fn header_columns(line: &str) -> Option<Vec<usize>> {
    let chars: Vec<char> = line.chars().collect();
    let text: String = chars.iter().collect();
    COLUMNS
        .iter()
        .map(|column| {
            let byte = text.find(column)?;
            Some(text[..byte].chars().count())
        })
        .collect()
}

pub fn for_event(jobs: Vec<PlannedJob>, act_args: &[String]) -> (String, Vec<PlannedJob>) {
    let named = act_args
        .iter()
        .find(|arg| jobs.iter().any(|job| job.events.contains(arg)));
    let event = named.cloned().unwrap_or_else(|| "push".to_string());
    let selected = jobs
        .into_iter()
        .filter(|job| job.events.contains(&event))
        .collect();
    (event, selected)
}

pub fn container_name(workflow: &str, job: &str) -> String {
    use sha2::{Digest, Sha256};
    let joined = format!("act-{workflow}/{job}");
    let sanitized: String = joined
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let name = sanitized.replace("--", "-");
    let hash = hex::encode(Sha256::digest(name.as_bytes()));
    let trimmed: String = name.chars().take(63).collect();
    format!("{}-{hash}", trimmed.trim_matches('-'))
}
