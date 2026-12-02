use std::collections::HashSet;

use doneyet_core::model::{RepoRef, RunsQuery};
use doneyet_core::ports::{PipelineProvider, ProviderError};

pub struct Subject<'a> {
    pub provider: &'a dyn PipelineProvider,
    pub repo: RepoRef,
    pub run_id: u64,
    pub missing_run_id: u64,
}

pub async fn run_neutral_suite(subject: Subject<'_>) {
    run_is_fetchable_and_listed(&subject).await;
    jobs_belong_to_the_run(&subject).await;
    log_offsets_return_suffixes(&subject).await;
    annotations_belong_to_their_job(&subject).await;
    graph_covers_the_jobs(&subject).await;
    missing_run_is_not_found(&subject).await;
}

async fn run_is_fetchable_and_listed(subject: &Subject<'_>) {
    let run = subject
        .provider
        .get_run(subject.run_id)
        .await
        .expect("get_run succeeds for the subject run");
    assert_eq!(run.id, subject.run_id);
    let page = subject
        .provider
        .list_runs(&RunsQuery {
            repo: subject.repo.clone(),
            branch: None,
            head_sha: None,
            event: None,
            limit: 20,
        })
        .await
        .expect("list_runs succeeds");
    assert!(
        page.runs.iter().any(|listed| listed.id == subject.run_id),
        "list_runs includes run {}",
        subject.run_id
    );
    assert!(page.total_count >= page.runs.len() as u64);
}

async fn jobs_belong_to_the_run(subject: &Subject<'_>) {
    let jobs = subject
        .provider
        .list_jobs(subject.run_id)
        .await
        .expect("list_jobs succeeds");
    assert!(!jobs.is_empty(), "the subject run has jobs");
    let mut ids = HashSet::new();
    for job in &jobs {
        assert_eq!(
            job.run_id, subject.run_id,
            "job {} belongs to the run",
            job.id
        );
        assert!(ids.insert(job.id), "job id {} is unique", job.id);
        let numbers: Vec<u64> = job.steps.iter().map(|step| step.number).collect();
        assert!(
            numbers.windows(2).all(|pair| pair[0] < pair[1]),
            "steps of job {} are ordered: {numbers:?}",
            job.id
        );
    }
}

async fn log_offsets_return_suffixes(subject: &Subject<'_>) {
    let jobs = subject
        .provider
        .list_jobs(subject.run_id)
        .await
        .expect("list_jobs succeeds");
    for job in &jobs {
        let all = match subject.provider.job_logs(job.id).await {
            Err(ProviderError::NotFound(_)) => continue,
            result => result.expect("job_logs succeeds, or is NotFound for a job without logs"),
        };
        let len = all.len() as u64;
        let whole = subject
            .provider
            .job_logs_from(job.id, 0)
            .await
            .expect("job_logs_from(0) succeeds");
        assert_eq!(whole.bytes, all);
        assert_eq!(whole.next_offset, len);
        let middle = len / 2;
        let suffix = subject
            .provider
            .job_logs_from(job.id, middle)
            .await
            .expect("job_logs_from(middle) succeeds");
        assert_eq!(suffix.bytes, all[middle as usize..]);
        assert_eq!(suffix.next_offset, len);
        let past = subject
            .provider
            .job_logs_from(job.id, len + 10)
            .await
            .expect("job_logs_from(past end) succeeds");
        assert!(past.bytes.is_empty());
        assert_eq!(past.next_offset, len);
    }
}

async fn annotations_belong_to_their_job(subject: &Subject<'_>) {
    let jobs = subject
        .provider
        .list_jobs(subject.run_id)
        .await
        .expect("list_jobs succeeds");
    for job in &jobs {
        let annotations = subject
            .provider
            .list_annotations(job.id)
            .await
            .expect("list_annotations succeeds");
        for annotation in annotations {
            assert_eq!(annotation.job_id, job.id);
            assert!(!annotation.message.is_empty());
        }
    }
}

async fn graph_covers_the_jobs(subject: &Subject<'_>) {
    let run = subject
        .provider
        .get_run(subject.run_id)
        .await
        .expect("get_run succeeds for the subject run");
    let Some(graph) = subject
        .provider
        .job_graph(&run)
        .await
        .expect("job_graph succeeds (Ok(None) when there is no graph)")
    else {
        return;
    };
    let mut keys = HashSet::new();
    for node in &graph.nodes {
        assert!(
            keys.insert(node.key.as_str()),
            "node key {} is unique",
            node.key
        );
    }
    for node in &graph.nodes {
        for need in &node.needs {
            assert!(
                keys.contains(need.as_str()),
                "{} needs {need}, which is a node",
                node.key
            );
        }
    }
    let jobs = subject
        .provider
        .list_jobs(subject.run_id)
        .await
        .expect("list_jobs succeeds");
    for job in &jobs {
        assert!(
            graph.node_for(&job.name).is_some(),
            "job {:?} belongs to a node of the graph",
            job.name
        );
    }
}

async fn missing_run_is_not_found(subject: &Subject<'_>) {
    let result = subject.provider.get_run(subject.missing_run_id).await;
    assert!(
        matches!(result, Err(ProviderError::NotFound(_))),
        "get_run(missing) must be NotFound, got {result:?}"
    );
}
