mod common;

use common::{FakeProvider, ImmediatePush, PageSink, Step0, hint, run_with};
use doneyet_app::{CommitWatchEngine, NoopPushSource, WatchConfig, WatchOutcome};
use doneyet_core::model::{Conclusion, Phase, RunsPage, RunsQuery};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn query() -> RunsQuery {
    RunsQuery {
        repo: common::repo(),
        branch: None,
        head_sha: Some("abc123".to_string()),
        event: None,
        limit: 20,
    }
}

fn config() -> WatchConfig {
    WatchConfig {
        active_interval: Duration::from_secs(3),
        idle_interval: Duration::from_secs(20),
        log_tail: None,
        log_toggle: None,
        log_grep: None,
        job: None,
        timeout: None,
    }
}

fn page(runs: Vec<doneyet_core::model::WorkflowRun>) -> Step0 {
    Step0::Page(RunsPage {
        total_count: runs.len() as u64,
        runs,
    })
}

fn sink(stop_after: usize) -> (Arc<Mutex<Vec<RunsPage>>>, PageSink, CancellationToken) {
    let shutdown = CancellationToken::new();
    let sink = PageSink {
        pages: Arc::new(Mutex::new(Vec::new())),
        cancel: shutdown.clone(),
        stop_after,
    };
    (sink.pages.clone(), sink, shutdown)
}

#[tokio::test(start_paused = true)]
async fn commit_watch_aggregates_worst_conclusion() {
    let provider = FakeProvider::new(vec![
        page(vec![
            run_with(2841, Phase::InProgress),
            run_with(2842, Phase::InProgress),
        ]),
        page(vec![
            run_with(2841, Phase::Done(Conclusion::Success)),
            run_with(2842, Phase::Done(Conclusion::Failure)),
        ]),
    ]);
    let (pages, mut sink, shutdown) = sink(2);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("watch succeeds");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Failure)
    ));
    assert_eq!(outcome.exit_code(), 1);
    assert_eq!(pages.lock().expect("pages poisoned").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn commit_watch_all_success_exits_zero() {
    let provider = FakeProvider::new(vec![page(vec![
        run_with(2841, Phase::Done(Conclusion::Success)),
        run_with(2842, Phase::Done(Conclusion::Success)),
    ])]);
    let (_, mut sink, shutdown) = sink(1);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("watch succeeds");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
}

#[tokio::test(start_paused = true)]
async fn commit_watch_timeout_only_maps_to_cancelled() {
    let provider = FakeProvider::new(vec![page(vec![run_with(
        2841,
        Phase::Done(Conclusion::TimedOut),
    )])]);
    let (_, mut sink, shutdown) = sink(1);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("watch succeeds");
    assert!(
        matches!(outcome, WatchOutcome::Completed(Conclusion::Cancelled)),
        "{outcome:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn commit_watch_empty_page_keeps_polling() {
    let provider = FakeProvider::new(vec![
        Step0::NoRun,
        page(vec![run_with(2841, Phase::Done(Conclusion::Success))]),
    ]);
    let (_, mut sink, shutdown) = sink(2);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("watch succeeds");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
}

#[tokio::test(start_paused = true)]
async fn commit_watch_cancel_returns_interrupted() {
    let provider = FakeProvider::new(vec![page(vec![run_with(2841, Phase::InProgress)])]);
    let (pages, mut sink, shutdown) = sink(1);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("watch succeeds");
    assert!(matches!(outcome, WatchOutcome::Interrupted));
    assert_eq!(outcome.exit_code(), 130);
    assert_eq!(pages.lock().expect("pages poisoned").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn commit_watch_survives_transport_error_then_completes() {
    let provider = FakeProvider::new(vec![
        Step0::Transport("connection reset".to_string()),
        page(vec![run_with(2841, Phase::Done(Conclusion::Success))]),
    ]);
    let (_, mut sink, shutdown) = sink(1);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("a transport error must not kill the watch");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
}

fn cancel_after(shutdown: &CancellationToken, after: Duration) {
    let cancel = shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(after).await;
        cancel.cancel();
    });
}

#[tokio::test(start_paused = true)]
async fn commit_watch_already_cancelled_returns_without_fetching() {
    let provider = FakeProvider::new(vec![page(vec![run_with(2841, Phase::InProgress)])]);
    let handle = provider.handle();
    let (pages, mut sink, shutdown) = sink(usize::MAX);
    shutdown.cancel();
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, WatchOutcome::Interrupted);
    assert_eq!(handle.fetches(), 0);
    assert!(pages.lock().expect("pages poisoned").is_empty());
}

#[tokio::test(start_paused = true)]
async fn commit_watch_waits_out_rate_limit_then_completes() {
    let provider = FakeProvider::new(vec![
        Step0::RateLimited(Duration::from_secs(10)),
        page(vec![run_with(2841, Phase::Done(Conclusion::Success))]),
    ]);
    let handle = provider.handle();
    let (pages, mut sink, shutdown) = sink(usize::MAX);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("a rate limit must not kill the watch");
    assert_eq!(outcome, WatchOutcome::Completed(Conclusion::Success));
    let calls = handle.locate_calls();
    assert_eq!(calls.len(), 2);
    assert!(
        calls[1] - calls[0] >= Duration::from_secs(10),
        "retry must wait retry_after, gap was {:?}",
        calls[1] - calls[0]
    );
    assert_eq!(pages.lock().expect("pages poisoned").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn commit_watch_push_hint_does_not_cut_rate_limit_backoff_short() {
    let provider = FakeProvider::new(vec![
        Step0::RateLimited(Duration::from_secs(10)),
        page(vec![run_with(2841, Phase::Done(Conclusion::Success))]),
    ]);
    let handle = provider.handle();
    let (_, mut sink, shutdown) = sink(usize::MAX);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(ImmediatePush::with_hints(vec![hint(), hint(), hint()])),
        config(),
        shutdown,
    );
    engine
        .run(query(), &mut sink)
        .await
        .expect("a rate limit must not kill the watch");
    let calls = handle.locate_calls();
    assert!(
        calls[1] - calls[0] >= Duration::from_secs(10),
        "a push hint must not override retry_after, gap was {:?}",
        calls[1] - calls[0]
    );
}

#[tokio::test(start_paused = true)]
async fn commit_watch_cancel_interrupts_rate_limit_backoff() {
    let provider = FakeProvider::new(vec![Step0::RateLimited(Duration::from_secs(30))]);
    let handle = provider.handle();
    let (_, mut sink, shutdown) = sink(usize::MAX);
    cancel_after(&shutdown, Duration::from_millis(1));
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let started = tokio::time::Instant::now();
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, WatchOutcome::Interrupted);
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(handle.fetches(), 1);
}

#[tokio::test(start_paused = true)]
async fn commit_watch_cancel_interrupts_transport_retry() {
    let provider = FakeProvider::new(vec![Step0::Transport("connection reset".to_string())]);
    let handle = provider.handle();
    let (_, mut sink, shutdown) = sink(usize::MAX);
    cancel_after(&shutdown, Duration::from_millis(1));
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .run(query(), &mut sink)
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, WatchOutcome::Interrupted);
    assert_eq!(handle.fetches(), 1);
}

#[tokio::test(start_paused = true)]
async fn commit_watch_aborts_on_non_retryable_provider_error() {
    let provider = FakeProvider::new(vec![Step0::Fail("bad credentials".to_string())]);
    let (pages, mut sink, shutdown) = sink(usize::MAX);
    let mut engine = CommitWatchEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let error = engine
        .run(query(), &mut sink)
        .await
        .expect_err("a non-retryable provider error aborts");
    assert!(
        matches!(error, doneyet_app::EngineError::Provider(_)),
        "{error}"
    );
    assert!(error.to_string().contains("bad credentials"), "{error}");
    assert!(pages.lock().expect("pages poisoned").is_empty());
}
