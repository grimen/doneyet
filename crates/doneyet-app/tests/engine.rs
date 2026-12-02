mod common;

use common::{
    FakeProvider, ImmediatePush, RecordingRenderer, Step0, failed_world, hint, job, repo,
    success_outcome, world,
};
use doneyet_app::{NoopPushSource, WatchConfig, WatchEngine, WatchOutcome, WatchTarget};
use doneyet_core::event::DomainEvent;
use doneyet_core::model::{Annotation, Conclusion, Phase, RunsQuery};
use doneyet_core::ports::ProviderError;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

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

fn query() -> RunsQuery {
    RunsQuery {
        repo: repo(),
        branch: None,
        head_sha: None,
        event: None,
        limit: 1,
    }
}

fn active_world() -> doneyet_core::model::World {
    world(Phase::InProgress, vec![job(1, "build", Phase::InProgress)])
}

fn terminal_world() -> doneyet_core::model::World {
    world(
        Phase::Done(Conclusion::Success),
        vec![job(1, "build", Phase::Done(Conclusion::Success))],
    )
}

#[tokio::test(start_paused = true)]
async fn renders_first_snapshot_then_completes() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch should succeed");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    let frames = renderer.frames();
    assert_eq!(frames.len(), 2, "one frame per fetch");
    assert_eq!(
        frames[0].1,
        vec![
            DomainEvent::RunStarted {
                run: frames[0].0.run.ref_of()
            },
            DomainEvent::JobAppeared {
                job: frames[0].0.jobs[0].ref_of()
            },
            DomainEvent::JobStarted {
                job: frames[0].0.jobs[0].ref_of()
            },
        ]
    );
    assert_eq!(
        frames[1].1,
        vec![
            DomainEvent::JobCompleted {
                job: frames[1].0.jobs[0].ref_of(),
                conclusion: Conclusion::Success,
            },
            DomainEvent::RunCompleted {
                run: frames[1].0.run.ref_of(),
                conclusion: Conclusion::Success,
            },
        ]
    );
    assert_eq!(renderer.finishes(), vec![success_outcome()]);
}

#[tokio::test(start_paused = true)]
async fn exits_on_first_snapshot_if_already_terminal() {
    let provider = FakeProvider::new(vec![Step0::World(terminal_world())]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("terminal watch should succeed");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    assert_eq!(renderer.frames().len(), 1);
    assert_eq!(renderer.finishes().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn keeps_polling_until_terminal() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch should succeed");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    assert_eq!(
        handle.fetches(),
        3,
        "engine must poll once per interval while active"
    );
}

#[tokio::test(start_paused = true)]
async fn push_hint_preempts_poll_interval() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(ImmediatePush::with_hints(vec![hint()])),
        config(),
        CancellationToken::new(),
    );
    let started = tokio::time::Instant::now();
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch should succeed");
    let elapsed = started.elapsed();
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    let calls = handle.locate_calls();
    assert_eq!(calls.len(), 3);
    let gap = calls[1] - calls[0];
    assert!(
        gap < Duration::from_secs(1),
        "push hint must preempt the 3s interval, gap was {gap:?}"
    );
    assert!(
        elapsed >= Duration::from_secs(3),
        "third fetch still waits for the interval, elapsed {elapsed:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn cancellation_returns_interrupted() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let shutdown = CancellationToken::new();
    let cancel = shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1)).await;
        cancel.cancel();
    });
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("cancelled watch is not an error");
    assert!(matches!(outcome, WatchOutcome::Interrupted));
    assert_eq!(handle.fetches(), 1, "no polling after cancellation");
}

#[tokio::test(start_paused = true)]
async fn latest_target_waits_until_run_appears() {
    let provider = FakeProvider::new(vec![
        Step0::NoRun,
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Latest(query()))
        .await
        .expect("watch should succeed");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    assert_eq!(handle.fetches(), 3);
    assert_eq!(
        renderer.frames().len(),
        2,
        "no frame while no run exists yet"
    );
}

#[tokio::test(start_paused = true)]
async fn push_failure_degrades_to_polling() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let started = tokio::time::Instant::now();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(common::DyingPush),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a dead push source must not kill the watch");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    assert_eq!(
        handle.fetches(),
        3,
        "engine must finish via polling after push death"
    );
    assert!(
        started.elapsed() >= Duration::from_secs(3),
        "poll interval must still be honored after push death"
    );
}

#[tokio::test(start_paused = true)]
async fn provider_error_aborts_watch() {
    let provider = FakeProvider::new(vec![Step0::Fail("upstream exploded".to_string())]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let err = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect_err("provider failure must abort");
    assert!(err.to_string().contains("upstream exploded"), "{err}");
}

#[tokio::test(start_paused = true)]
async fn terminal_run_with_failed_conclusion_maps_exit_code() {
    let failed_world = world(
        Phase::Done(Conclusion::Failure),
        vec![job(1, "test", Phase::Done(Conclusion::Failure))],
    );
    let provider = FakeProvider::new(vec![Step0::World(failed_world)]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Latest(query()))
        .await
        .expect("watch should succeed");
    match outcome {
        WatchOutcome::Completed(conclusion) => {
            assert_eq!(conclusion, Conclusion::Failure);
            assert_eq!(conclusion.exit_code(), 1);
        }
        other => panic!("expected completion, got {other:?}"),
    }
}

#[test]
fn outcome_exit_codes() {
    assert_eq!(WatchOutcome::Completed(Conclusion::Success).exit_code(), 0);
    assert_eq!(
        WatchOutcome::Completed(Conclusion::Cancelled).exit_code(),
        2
    );
    assert_eq!(WatchOutcome::Interrupted.exit_code(), 130);
}

#[tokio::test(start_paused = true)]
async fn watch_enriches_frames_with_workflow_stats() {
    let history = vec![
        common::run(doneyet_core::model::Phase::Done(Conclusion::Success)),
        common::run(doneyet_core::model::Phase::Done(Conclusion::Success)),
    ];
    let provider = FakeProvider::with_history(
        vec![Step0::World(active_world()), Step0::World(terminal_world())],
        history,
    );
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    let frames = renderer.frames();
    assert_eq!(frames.len(), 2);
    let stats = frames[0].0.stats.as_ref().expect("stats on first frame");
    assert_eq!(stats.median_duration_secs(), Some(179));
    assert!(frames[1].0.stats.is_some(), "stats persist across frames");
}

#[tokio::test(start_paused = true)]
async fn missing_history_still_watches_without_stats() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Latest(query()))
        .await
        .expect("watch succeeds without history");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    let frames = renderer.frames();
    assert!(frames[0].0.stats.is_none());
}

#[tokio::test(start_paused = true)]
async fn channel_push_delivers_hints_and_preempts_polling() {
    use doneyet_app::ChannelPushSource;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let (hints, push) = ChannelPushSource::channel();
    let started = tokio::time::Instant::now();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1)).await;
        let _ = hints.send(hint());
        tokio::time::sleep(Duration::from_secs(60)).await;
        let _ = hints;
    });
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(push),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    let calls = handle.locate_calls();
    assert_eq!(calls.len(), 3);
    let gap = calls[1] - calls[0];
    assert!(
        gap < Duration::from_secs(1),
        "channel hint must preempt the interval, gap was {gap:?}"
    );
    assert!(started.elapsed() >= Duration::from_secs(3));
}

#[tokio::test(start_paused = true)]
async fn closed_channel_push_degrades_to_polling() {
    use doneyet_app::ChannelPushSource;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let renderer = RecordingRenderer::default();
    let (hints, push) = ChannelPushSource::channel();
    drop(hints);
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(push),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a closed push channel must not kill the watch");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
}

struct PageSink {
    pages: std::sync::Arc<std::sync::Mutex<Vec<doneyet_core::model::RunsPage>>>,
    cancel: CancellationToken,
    stop_after: usize,
}

impl doneyet_app::BoardSink for PageSink {
    fn render_page(
        &mut self,
        page: &doneyet_core::model::RunsPage,
    ) -> Result<(), doneyet_core::ports::RenderError> {
        let mut pages = self.pages.lock().expect("pages poisoned");
        pages.push(page.clone());
        if pages.len() >= self.stop_after {
            self.cancel.cancel();
        }
        Ok(())
    }
}

fn dash_query() -> RunsQuery {
    RunsQuery {
        repo: repo(),
        branch: None,
        head_sha: None,
        event: None,
        limit: 5,
    }
}

fn dash_config() -> doneyet_app::DashConfig {
    doneyet_app::DashConfig {
        interval: Duration::from_secs(3),
        timeout: None,
    }
}

#[tokio::test(start_paused = true)]
async fn dash_renders_each_page_until_cancel() {
    use doneyet_app::{DashEngine, DashOutcome};

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let pages = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let shutdown = CancellationToken::new();
    let mut sink = PageSink {
        pages: pages.clone(),
        cancel: shutdown.clone(),
        stop_after: 2,
    };
    let mut engine = DashEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        dash_config(),
        shutdown,
    );
    let outcome = engine
        .run(dash_query(), &mut sink)
        .await
        .expect("cancel is not an error");
    assert!(matches!(outcome, DashOutcome::Interrupted));
    assert_eq!(outcome.exit_code(), 130);
    let rendered = pages.lock().expect("pages poisoned");
    assert_eq!(rendered.len(), 2);
    assert_eq!(rendered[0].runs[0].id, 2841);
    assert!(rendered[1].runs[0].phase.is_terminal());
}

#[tokio::test(start_paused = true)]
async fn dash_hint_preempts_interval() {
    use doneyet_app::{ChannelPushSource, DashEngine};

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
    ]);
    let handle = provider.handle();
    let (hints, push) = ChannelPushSource::channel();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1)).await;
        let _ = hints.send(hint());
        tokio::time::sleep(Duration::from_secs(60)).await;
        let _ = hints;
    });
    let shutdown = CancellationToken::new();
    let mut sink = PageSink {
        pages: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        cancel: shutdown.clone(),
        stop_after: 2,
    };
    let mut engine = DashEngine::new(Box::new(provider), Box::new(push), dash_config(), shutdown);
    engine
        .run(dash_query(), &mut sink)
        .await
        .expect("cancel is not an error");
    let calls = handle.locate_calls();
    assert_eq!(calls.len(), 2);
    let gap = calls[1] - calls[0];
    assert!(
        gap < Duration::from_secs(1),
        "hint must preempt the interval, gap was {gap:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn dash_closed_channel_falls_back_to_polling() {
    use doneyet_app::{ChannelPushSource, DashEngine, DashOutcome};

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(active_world()),
    ]);
    let handle = provider.handle();
    let (hints, push) = ChannelPushSource::channel();
    drop(hints);
    let shutdown = CancellationToken::new();
    let mut sink = PageSink {
        pages: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        cancel: shutdown.clone(),
        stop_after: 3,
    };
    let mut engine = DashEngine::new(Box::new(provider), Box::new(push), dash_config(), shutdown);
    let outcome = engine
        .run(dash_query(), &mut sink)
        .await
        .expect("a closed push channel must not kill the board");
    assert!(matches!(outcome, DashOutcome::Interrupted));
    let calls = handle.locate_calls();
    assert_eq!(calls.len(), 3);
    assert!(
        calls[2] - calls[1] >= Duration::from_secs(3),
        "after the channel closes, the next refresh must wait out the interval"
    );
}

#[tokio::test(start_paused = true)]
async fn dash_provider_error_aborts() {
    use doneyet_app::DashEngine;

    let provider = FakeProvider::new(vec![Step0::Fail("boom".to_string())]);
    let shutdown = CancellationToken::new();
    let mut sink = PageSink {
        pages: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        cancel: shutdown.clone(),
        stop_after: 1,
    };
    let mut engine = DashEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        dash_config(),
        shutdown,
    );
    let error = engine
        .run(dash_query(), &mut sink)
        .await
        .expect_err("provider failure aborts");
    assert!(error.to_string().contains("boom"), "{error}");
    assert!(sink.pages.lock().expect("pages poisoned").is_empty());
}

#[tokio::test(start_paused = true)]
async fn dash_survives_transport_error_then_sees_run() {
    use doneyet_app::{DashEngine, DashOutcome};

    let provider = FakeProvider::new(vec![
        Step0::Transport("connection reset".to_string()),
        Step0::World(active_world()),
    ]);
    let pages = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let shutdown = CancellationToken::new();
    let mut sink = PageSink {
        pages: pages.clone(),
        cancel: shutdown.clone(),
        stop_after: usize::MAX,
    };
    let mut engine = DashEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        doneyet_app::DashConfig {
            timeout: Some(Duration::from_secs(10)),
            ..dash_config()
        },
        shutdown,
    );
    let outcome = engine
        .run(dash_query(), &mut sink)
        .await
        .expect("a transport error must not kill the board");
    assert!(matches!(outcome, DashOutcome::TimedOut));
    let rendered = pages.lock().expect("pages poisoned");
    assert!(
        !rendered.is_empty(),
        "the active run page must render after the transport error"
    );
    assert_eq!(rendered[0].runs[0].id, 2841);
}

fn logs_config(tail: usize) -> WatchConfig {
    WatchConfig {
        log_tail: Some(tail),
        ..config()
    }
}

#[tokio::test(start_paused = true)]
async fn watch_appends_log_tails_from_the_previous_offset() {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"one\n".to_vec(),
            next_offset: 4,
        }),
    );
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"two\nthree\n".to_vec(),
            next_offset: 14,
        }),
    );
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        logs_config(2),
        CancellationToken::new(),
    );
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("log tail must not fail the watch");
    let frames = renderer.frames();
    assert_eq!(frames[0].0.job_logs[0].lines, vec!["one".to_string()]);
    assert_eq!(
        frames[1].0.job_logs[0].lines,
        vec!["two".to_string(), "three".to_string()]
    );
    assert_eq!(handle.log_calls(), vec![(1, 0), (1, 4)]);
}

#[tokio::test(start_paused = true)]
async fn log_fetch_failure_does_not_abort_watch() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_log(1, Err("logs down".to_string()));
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        logs_config(5),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a dead log fetch must not kill the watch");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    assert!(renderer.frames()[0].0.job_logs.is_empty());
}

#[tokio::test(start_paused = true)]
async fn replaced_log_is_refetched_from_the_start() {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"hello\n".to_vec(),
            next_offset: 6,
        }),
    );
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: Vec::new(),
            next_offset: 0,
        }),
    );
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"new\n".to_vec(),
            next_offset: 4,
        }),
    );
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        logs_config(20),
        CancellationToken::new(),
    );
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("replaced log must not fail the watch");
    assert_eq!(
        renderer.frames()[1].0.job_logs[0].lines,
        vec!["new".to_string()]
    );
    assert_eq!(handle.log_calls(), vec![(1, 0), (1, 6), (1, 0)]);
}

#[tokio::test(start_paused = true)]
async fn watch_surfaces_failed_job_annotations() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(failed_world()),
    ]);
    provider.script_annotations(
        2,
        Ok(vec![Annotation {
            job_id: 2,
            path: Some("src/lib.rs".to_string()),
            start_line: Some(42),
            message: "unused variable: x".to_string(),
        }]),
    );
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Failure)
    ));
    let frames = renderer.frames();
    let last_frame = &frames.last().expect("at least one frame");
    assert_eq!(last_frame.0.annotations.len(), 1);
    assert_eq!(last_frame.0.annotations[0].job_id, 2);
    assert_eq!(last_frame.0.annotations[0].message, "unused variable: x");
}

#[tokio::test(start_paused = true)]
async fn annotation_fetch_failure_does_not_abort_watch() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(failed_world()),
    ]);
    provider.script_annotations(2, Err("annotations service down".to_string()));
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("annotation error must not kill the watch");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Failure)
    ));
}

#[tokio::test(start_paused = true)]
async fn watch_survives_rate_limited_fetch_then_completes() {
    let provider = FakeProvider::new(vec![
        Step0::RateLimited(Duration::from_secs(1)),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let start = tokio::time::Instant::now();
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("rate limit must not kill the watch");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    assert!(
        start.elapsed() >= Duration::from_secs(1),
        "watch must back off for at least the retry_after duration"
    );
}

#[tokio::test(start_paused = true)]
async fn cancel_interrupts_rate_limit_backoff() {
    let provider = FakeProvider::new(vec![
        Step0::RateLimited(Duration::from_secs(10)),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let shutdown = CancellationToken::new();
    let cancel = shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1)).await;
        cancel.cancel();
    });
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(RecordingRenderer::default()),
        Box::new(NoopPushSource),
        config(),
        shutdown,
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("cancelled watch is not an error");
    assert!(matches!(outcome, WatchOutcome::Interrupted));
}

#[tokio::test(start_paused = true)]
async fn watch_survives_transport_error_then_completes() {
    let provider = FakeProvider::new(vec![
        Step0::Transport("connection reset".to_string()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a transport error must not kill the watch");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    assert_eq!(
        renderer.frames().len(),
        2,
        "one frame per fetch after the transport error"
    );
}

#[tokio::test(start_paused = true)]
async fn watch_times_out_when_run_never_terminates() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
    ]);
    let started = tokio::time::Instant::now();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(RecordingRenderer::default()),
        Box::new(NoopPushSource),
        WatchConfig {
            timeout: Some(Duration::from_secs(2)),
            ..config()
        },
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("timing out is not an error");
    assert!(matches!(outcome, WatchOutcome::TimedOut));
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "must not return before the deadline, elapsed {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn watch_completes_before_timeout() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        WatchConfig {
            timeout: Some(Duration::from_secs(3600)),
            ..config()
        },
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds before the timeout");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    assert_eq!(renderer.frames().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn watch_with_job_filter_renders_only_matching_jobs() {
    let provider = FakeProvider::new(vec![
        Step0::World(world(
            Phase::InProgress,
            vec![
                job(1, "build (linux)", Phase::InProgress),
                job(2, "test (macos-latest)", Phase::InProgress),
            ],
        )),
        Step0::World(world(
            Phase::Done(Conclusion::Success),
            vec![
                job(1, "build (linux)", Phase::Done(Conclusion::Success)),
                job(2, "test (macos-latest)", Phase::Done(Conclusion::Success)),
            ],
        )),
    ]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        WatchConfig {
            job: Some("test".to_string()),
            ..config()
        },
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch should succeed");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    let frames = renderer.frames();
    assert!(!frames.is_empty(), "at least one frame must render");
    for (frame, _) in &frames {
        let names: Vec<&str> = frame.jobs.iter().map(|job| job.name.as_str()).collect();
        assert_eq!(names, vec!["test (macos-latest)"], "{names:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn watch_with_job_filter_continues_when_no_jobs_match() {
    let provider = FakeProvider::new(vec![
        Step0::World(world(
            Phase::InProgress,
            vec![
                job(1, "build (linux)", Phase::InProgress),
                job(2, "test (macos-latest)", Phase::InProgress),
            ],
        )),
        Step0::World(world(
            Phase::Done(Conclusion::Success),
            vec![
                job(1, "build (linux)", Phase::Done(Conclusion::Success)),
                job(2, "test (macos-latest)", Phase::Done(Conclusion::Success)),
            ],
        )),
    ]);
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        WatchConfig {
            job: Some("nope".to_string()),
            ..config()
        },
        CancellationToken::new(),
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("an empty filtered job list must not stop the watch");
    assert!(matches!(
        outcome,
        WatchOutcome::Completed(Conclusion::Success)
    ));
    let frames = renderer.frames();
    assert!(!frames.is_empty(), "at least one frame must render");
    for (frame, _) in &frames {
        assert!(frame.jobs.is_empty(), "no job may survive the filter");
    }
}

#[tokio::test(start_paused = true)]
async fn dash_times_out_when_runs_never_finish() {
    use doneyet_app::{DashEngine, DashOutcome};

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
    ]);
    let started = tokio::time::Instant::now();
    let shutdown = CancellationToken::new();
    let mut sink = PageSink {
        pages: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        cancel: shutdown.clone(),
        stop_after: usize::MAX,
    };
    let mut engine = DashEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        doneyet_app::DashConfig {
            timeout: Some(Duration::from_secs(2)),
            ..dash_config()
        },
        shutdown,
    );
    let outcome = engine
        .run(dash_query(), &mut sink)
        .await
        .expect("timing out is not an error");
    assert!(matches!(outcome, DashOutcome::TimedOut));
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "must not return before the deadline, elapsed {:?}",
        started.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn dash_completes_before_timeout() {
    use doneyet_app::{DashEngine, DashOutcome};

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let shutdown = CancellationToken::new();
    let mut sink = PageSink {
        pages: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        cancel: shutdown.clone(),
        stop_after: 2,
    };
    let mut engine = DashEngine::new(
        Box::new(provider),
        Box::new(NoopPushSource),
        doneyet_app::DashConfig {
            timeout: Some(Duration::from_secs(3600)),
            ..dash_config()
        },
        shutdown,
    );
    let outcome = engine
        .run(dash_query(), &mut sink)
        .await
        .expect("cancel is not an error");
    assert!(matches!(outcome, DashOutcome::Interrupted));
}

fn timed_job(name: &str, phase: Phase, secs: i64) -> doneyet_core::model::Job {
    let mut job = common::job(9, name, phase);
    let started = common::ts("2026-09-20T10:00:00Z");
    job.started_at = Some(started);
    job.completed_at = Some(
        started
            .checked_add(jiff::Span::new().seconds(secs))
            .unwrap(),
    );
    job
}

async fn watch_to_end(provider: FakeProvider) -> RecordingRenderer {
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    renderer
}

#[tokio::test(start_paused = true)]
async fn job_references_come_from_the_newest_finished_past_run() {
    let history = vec![
        common::run_with(2841, Phase::InProgress),
        common::run_with(2840, Phase::Done(Conclusion::Failure)),
        common::run_with(2839, Phase::Done(Conclusion::Success)),
    ];
    let provider = FakeProvider::with_history(
        vec![Step0::World(active_world()), Step0::World(terminal_world())],
        history,
    )
    .with_past_jobs(
        2840,
        vec![
            timed_job("build", Phase::Done(Conclusion::Success), 100),
            timed_job("test", Phase::Done(Conclusion::Failure), 40),
        ],
    )
    .with_past_jobs(
        2839,
        vec![timed_job("build", Phase::Done(Conclusion::Success), 500)],
    );
    let frames = watch_to_end(provider).await.frames();
    let stats = frames[0].0.stats.as_ref().expect("stats");
    assert_eq!(stats.last_job_secs("build"), Some(100));
    assert_eq!(stats.last_job_secs("test"), None);
    assert!(frames[1].0.stats.as_ref().unwrap().has_job_history());
}

#[tokio::test(start_paused = true)]
async fn past_jobs_are_fetched_once_per_watch() {
    let history = vec![common::run_with(2840, Phase::Done(Conclusion::Success))];
    let provider = FakeProvider::with_history(
        vec![
            Step0::World(active_world()),
            Step0::World(active_world()),
            Step0::World(terminal_world()),
        ],
        history,
    )
    .with_past_jobs(
        2840,
        vec![timed_job("build", Phase::Done(Conclusion::Success), 100)],
    );
    let state = provider.handle();
    watch_to_end(provider).await;
    assert_eq!(state.past_job_calls(), [2840]);
}

struct FlipOnRender {
    inner: RecordingRenderer,
    toggle: doneyet_app::LogToggle,
    flip_after: Vec<usize>,
    seen: usize,
}

impl doneyet_core::ports::Renderer for FlipOnRender {
    fn render(
        &mut self,
        world: &doneyet_core::model::World,
        events: &[DomainEvent],
    ) -> doneyet_core::ports::RenderResult<()> {
        self.inner.render(world, events)?;
        if self.flip_after.contains(&self.seen) {
            self.toggle.flip();
        }
        self.seen += 1;
        Ok(())
    }

    fn finish(
        &mut self,
        outcome: &doneyet_core::model::Outcome,
    ) -> doneyet_core::ports::RenderResult<()> {
        self.inner.finish(outcome)
    }
}

async fn watch_with_toggle(
    provider: FakeProvider,
    log_tail: Option<usize>,
    starts_on: bool,
    flip_after: Vec<usize>,
) -> RecordingRenderer {
    let toggle = doneyet_app::LogToggle::new(starts_on);
    let recorder = RecordingRenderer::default();
    let renderer = FlipOnRender {
        inner: recorder.clone(),
        toggle: toggle.clone(),
        flip_after,
        seen: 0,
    };
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(NoopPushSource),
        WatchConfig {
            log_tail,
            log_toggle: Some(toggle),
            ..config()
        },
        CancellationToken::new(),
    );
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    recorder
}

fn log_lines(frame: &doneyet_core::model::World) -> Vec<String> {
    frame
        .job_logs
        .iter()
        .flat_map(|log| log.lines.clone())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn toggled_off_logs_are_neither_fetched_nor_shown() {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"one\n".to_vec(),
            next_offset: 4,
        }),
    );
    let handle = provider.handle();
    let frames = watch_with_toggle(provider, None, false, vec![0, 1])
        .await
        .frames();
    assert!(log_lines(&frames[0].0).is_empty(), "starts hidden");
    assert_eq!(log_lines(&frames[1].0), ["one"], "shown after l");
    assert!(log_lines(&frames[2].0).is_empty(), "hidden again");
    assert_eq!(
        handle.log_calls(),
        vec![(1, 0)],
        "nothing fetched while hidden"
    );
}

#[tokio::test(start_paused = true)]
async fn showing_logs_again_continues_from_where_they_left_off() {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    for (bytes, next_offset) in [(&b"one\n"[..], 4), (&b"two\n"[..], 8)] {
        provider.script_log(
            1,
            Ok(LogChunk {
                bytes: bytes.to_vec(),
                next_offset,
            }),
        );
    }
    let handle = provider.handle();
    let frames = watch_with_toggle(provider, Some(5), true, vec![0, 1])
        .await
        .frames();
    assert_eq!(log_lines(&frames[0].0), ["one"]);
    assert!(log_lines(&frames[1].0).is_empty());
    assert_eq!(log_lines(&frames[2].0), ["one", "two"]);
    assert_eq!(handle.log_calls(), vec![(1, 0), (1, 4)]);
}

#[tokio::test(start_paused = true)]
async fn logs_shown_with_l_roll_one_line_by_default() {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    for (bytes, next_offset) in [(&b"one\ntwo\n"[..], 8), (&b"three\n"[..], 14)] {
        provider.script_log(
            1,
            Ok(LogChunk {
                bytes: bytes.to_vec(),
                next_offset,
            }),
        );
    }
    let frames = watch_with_toggle(provider, None, true, vec![])
        .await
        .frames();
    assert_eq!(log_lines(&frames[0].0), ["two"], "only the newest line");
    assert_eq!(log_lines(&frames[1].0), ["three"], "and it rolls forward");
}

type ToggleAction = (usize, fn(&doneyet_app::LogToggle));

struct ActOnRender {
    inner: RecordingRenderer,
    toggle: doneyet_app::LogToggle,
    actions: Vec<ToggleAction>,
    seen: usize,
}

impl doneyet_core::ports::Renderer for ActOnRender {
    fn render(
        &mut self,
        world: &doneyet_core::model::World,
        events: &[DomainEvent],
    ) -> doneyet_core::ports::RenderResult<()> {
        self.inner.render(world, events)?;
        for (after, action) in &self.actions {
            if *after == self.seen {
                action(&self.toggle);
            }
        }
        self.seen += 1;
        Ok(())
    }

    fn finish(
        &mut self,
        outcome: &doneyet_core::model::Outcome,
    ) -> doneyet_core::ports::RenderResult<()> {
        self.inner.finish(outcome)
    }
}

async fn watch_with_actions(
    provider: FakeProvider,
    toggle: doneyet_app::LogToggle,
    actions: Vec<ToggleAction>,
) -> RecordingRenderer {
    let recorder = RecordingRenderer::default();
    let renderer = ActOnRender {
        inner: recorder.clone(),
        toggle: toggle.clone(),
        actions,
        seen: 0,
    };
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer),
        Box::new(NoopPushSource),
        WatchConfig {
            log_toggle: Some(toggle),
            ..config()
        },
        CancellationToken::new(),
    );
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    recorder
}

fn twelve_lines() -> FakeProvider {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    let text: String = (1..=12).map(|n| format!("l{n}\n")).collect();
    let length = text.len() as u64;
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: text.into_bytes(),
            next_offset: length,
        }),
    );
    provider
}

fn lines(range: std::ops::RangeInclusive<u32>) -> Vec<String> {
    range.map(|n| format!("l{n}")).collect()
}

#[tokio::test(start_paused = true)]
async fn expanding_shows_ten_lines_at_once_and_collapsing_goes_back_to_one() {
    let toggle = doneyet_app::LogToggle::new(true);
    let frames = watch_with_actions(
        twelve_lines(),
        toggle,
        vec![
            (0, |toggle| {
                toggle.expand();
            }),
            (1, |toggle| {
                toggle.expand();
            }),
        ],
    )
    .await
    .frames();
    assert_eq!(log_lines(&frames[0].0), ["l12"]);
    assert_eq!(
        log_lines(&frames[1].0),
        lines(3..=12),
        "lines already received appear without waiting for more output"
    );
    assert_eq!(log_lines(&frames[2].0), ["l12"]);
}

#[tokio::test(start_paused = true)]
async fn expanding_hidden_logs_shows_them_expanded() {
    let toggle = doneyet_app::LogToggle::new(false);
    let frames = watch_with_actions(
        twelve_lines(),
        toggle,
        vec![(0, |toggle| {
            toggle.expand();
        })],
    )
    .await
    .frames();
    assert!(log_lines(&frames[0].0).is_empty());
    assert_eq!(log_lines(&frames[1].0), lines(3..=12));
}

#[test]
fn expand_switches_size_and_turns_logs_on() {
    let toggle = doneyet_app::LogToggle::new(false);
    assert!(!toggle.is_expanded());
    assert!(toggle.expand(), "expand returns the new state");
    assert!(toggle.is_on() && toggle.is_expanded());
    assert!(!toggle.clone().expand(), "clones share the switch");
    assert!(toggle.is_on(), "collapsing keeps logs shown");
}

#[test]
fn log_toggle_flips_and_reports() {
    let toggle = doneyet_app::LogToggle::new(false);
    assert!(!toggle.is_on());
    assert!(toggle.flip(), "flip returns the new state");
    assert!(toggle.clone().is_on(), "clones share the switch");
    assert!(!toggle.flip());
}

fn cancel_after(shutdown: &CancellationToken, after: Duration) {
    let cancel = shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(after).await;
        cancel.cancel();
    });
}

fn dash_sink(shutdown: &CancellationToken, stop_after: usize) -> PageSink {
    PageSink {
        pages: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        cancel: shutdown.clone(),
        stop_after,
    }
}

fn dash_engine(
    provider: FakeProvider,
    push: Box<dyn doneyet_core::ports::PushSource>,
    shutdown: &CancellationToken,
) -> doneyet_app::DashEngine {
    doneyet_app::DashEngine::new(Box::new(provider), push, dash_config(), shutdown.clone())
}

#[test]
fn default_configs_poll_without_logs_filters_or_deadline() {
    let watch = WatchConfig::default();
    assert_eq!(watch.active_interval, Duration::from_secs(3));
    assert!(watch.idle_interval >= watch.active_interval);
    assert_eq!(watch.log_tail, None);
    assert!(watch.log_toggle.is_none());
    assert_eq!(watch.log_grep, None);
    assert_eq!(watch.job, None);
    assert_eq!(watch.timeout, None);
    let dash = doneyet_app::DashConfig::default();
    assert!(dash.interval > Duration::ZERO);
    assert_eq!(dash.timeout, None);
}

#[tokio::test(start_paused = true)]
async fn dash_already_cancelled_returns_without_fetching() {
    use doneyet_app::DashOutcome;

    let provider = FakeProvider::new(vec![Step0::World(active_world())]);
    let handle = provider.handle();
    let shutdown = CancellationToken::new();
    shutdown.cancel();
    let mut sink = dash_sink(&shutdown, usize::MAX);
    let mut engine = dash_engine(provider, Box::new(NoopPushSource), &shutdown);
    let outcome = engine
        .run(dash_query(), &mut sink)
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, DashOutcome::Interrupted);
    assert_eq!(handle.fetches(), 0);
    assert!(sink.pages.lock().expect("pages poisoned").is_empty());
}

#[tokio::test(start_paused = true)]
async fn dash_waits_out_rate_limit_then_renders() {
    let provider = FakeProvider::new(vec![
        Step0::RateLimited(Duration::from_secs(10)),
        Step0::World(active_world()),
    ]);
    let handle = provider.handle();
    let shutdown = CancellationToken::new();
    let mut sink = dash_sink(&shutdown, 1);
    let mut engine = dash_engine(provider, Box::new(NoopPushSource), &shutdown);
    engine
        .run(dash_query(), &mut sink)
        .await
        .expect("a rate limit must not kill the board");
    let calls = handle.locate_calls();
    assert_eq!(calls.len(), 2);
    assert!(
        calls[1] - calls[0] >= Duration::from_secs(10),
        "retry must wait retry_after, gap was {:?}",
        calls[1] - calls[0]
    );
    assert_eq!(sink.pages.lock().expect("pages poisoned").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn dash_push_hint_does_not_cut_rate_limit_backoff_short() {
    let provider = FakeProvider::new(vec![
        Step0::RateLimited(Duration::from_secs(10)),
        Step0::World(active_world()),
    ]);
    let handle = provider.handle();
    let shutdown = CancellationToken::new();
    let mut sink = dash_sink(&shutdown, 1);
    let mut engine = dash_engine(
        provider,
        Box::new(ImmediatePush::with_hints(vec![hint(), hint(), hint()])),
        &shutdown,
    );
    engine
        .run(dash_query(), &mut sink)
        .await
        .expect("a rate limit must not kill the board");
    let calls = handle.locate_calls();
    assert!(
        calls[1] - calls[0] >= Duration::from_secs(10),
        "a push hint must not override retry_after, gap was {:?}",
        calls[1] - calls[0]
    );
}

#[tokio::test(start_paused = true)]
async fn dash_cancel_interrupts_rate_limit_backoff() {
    use doneyet_app::DashOutcome;

    let provider = FakeProvider::new(vec![Step0::RateLimited(Duration::from_secs(30))]);
    let handle = provider.handle();
    let shutdown = CancellationToken::new();
    cancel_after(&shutdown, Duration::from_millis(1));
    let mut sink = dash_sink(&shutdown, usize::MAX);
    let mut engine = dash_engine(provider, Box::new(NoopPushSource), &shutdown);
    let started = tokio::time::Instant::now();
    let outcome = engine
        .run(dash_query(), &mut sink)
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, DashOutcome::Interrupted);
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(handle.fetches(), 1);
}

#[tokio::test(start_paused = true)]
async fn dash_cancel_interrupts_transport_retry() {
    use doneyet_app::DashOutcome;

    let provider = FakeProvider::new(vec![Step0::Transport("connection reset".to_string())]);
    let handle = provider.handle();
    let shutdown = CancellationToken::new();
    cancel_after(&shutdown, Duration::from_millis(1));
    let mut sink = dash_sink(&shutdown, usize::MAX);
    let mut engine = dash_engine(provider, Box::new(NoopPushSource), &shutdown);
    let outcome = engine
        .run(dash_query(), &mut sink)
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, DashOutcome::Interrupted);
    assert_eq!(handle.fetches(), 1);
}

fn watch_engine(provider: FakeProvider, config: WatchConfig) -> (WatchEngine, RecordingRenderer) {
    watch_engine_with(provider, config, CancellationToken::new())
}

fn watch_engine_with(
    provider: FakeProvider,
    config: WatchConfig,
    shutdown: CancellationToken,
) -> (WatchEngine, RecordingRenderer) {
    let renderer = RecordingRenderer::default();
    let engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config,
        shutdown,
    );
    (engine, renderer)
}

#[tokio::test(start_paused = true)]
async fn watch_already_cancelled_returns_without_fetching() {
    let provider = FakeProvider::new(vec![Step0::World(active_world())]);
    let handle = provider.handle();
    let shutdown = CancellationToken::new();
    shutdown.cancel();
    let (mut engine, renderer) = watch_engine_with(provider, config(), shutdown);
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, WatchOutcome::Interrupted);
    assert_eq!(handle.fetches(), 0);
    assert!(renderer.frames().is_empty());
}

#[tokio::test(start_paused = true)]
async fn watch_with_zero_timeout_times_out_without_fetching() {
    let provider = FakeProvider::new(vec![Step0::World(active_world())]);
    let handle = provider.handle();
    let (mut engine, renderer) = watch_engine(
        provider,
        WatchConfig {
            timeout: Some(Duration::ZERO),
            ..config()
        },
    );
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("timing out is not an error");
    assert_eq!(outcome, WatchOutcome::TimedOut);
    assert_eq!(outcome.exit_code(), 2);
    assert_eq!(handle.fetches(), 0);
    assert!(renderer.frames().is_empty());
}

#[tokio::test(start_paused = true)]
async fn watch_times_out_while_waiting_for_a_run_to_appear() {
    let provider = FakeProvider::new(vec![Step0::NoRun]);
    let (mut engine, renderer) = watch_engine(
        provider,
        WatchConfig {
            timeout: Some(Duration::from_secs(5)),
            ..config()
        },
    );
    let started = tokio::time::Instant::now();
    let outcome = engine
        .watch(WatchTarget::Latest(query()))
        .await
        .expect("timing out is not an error");
    assert_eq!(outcome, WatchOutcome::TimedOut);
    assert!(started.elapsed() >= Duration::from_secs(5));
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(renderer.frames().is_empty());
}

#[tokio::test(start_paused = true)]
async fn watch_times_out_while_retrying_a_transport_error() {
    let provider = FakeProvider::new(vec![Step0::Transport("connection reset".to_string())]);
    let (mut engine, renderer) = watch_engine(
        provider,
        WatchConfig {
            timeout: Some(Duration::from_secs(5)),
            ..config()
        },
    );
    let started = tokio::time::Instant::now();
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a transport error must not kill the watch");
    assert_eq!(outcome, WatchOutcome::TimedOut);
    assert!(started.elapsed() >= Duration::from_secs(5));
    assert!(renderer.frames().is_empty());
}

#[tokio::test(start_paused = true)]
async fn watch_push_hint_does_not_cut_rate_limit_backoff_short() {
    let provider = FakeProvider::new(vec![
        Step0::RateLimited(Duration::from_secs(10)),
        Step0::World(terminal_world()),
    ]);
    let handle = provider.handle();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(RecordingRenderer::default()),
        Box::new(ImmediatePush::with_hints(vec![hint(), hint(), hint()])),
        config(),
        CancellationToken::new(),
    );
    engine
        .watch(WatchTarget::Run(2841))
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
async fn watch_waits_out_rate_limited_job_listing_then_completes() {
    use doneyet_core::ports::ProviderError;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_jobs(
        2841,
        Err(ProviderError::RateLimited {
            retry_after: Duration::from_secs(10),
        }),
    );
    let handle = provider.handle();
    let (mut engine, renderer) = watch_engine(provider, config());
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a rate limit must not kill the watch");
    assert_eq!(outcome, WatchOutcome::Completed(Conclusion::Success));
    let calls = handle.locate_calls();
    assert_eq!(calls.len(), 2);
    assert!(calls[1] - calls[0] >= Duration::from_secs(10));
    assert_eq!(renderer.frames().len(), 1, "no frame without jobs");
}

#[tokio::test(start_paused = true)]
async fn watch_survives_transport_error_listing_jobs() {
    use doneyet_core::ports::ProviderError;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_jobs(
        2841,
        Err(ProviderError::Transport("connection reset".to_string())),
    );
    let (mut engine, renderer) = watch_engine(provider, config());
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a transport error must not kill the watch");
    assert_eq!(outcome, WatchOutcome::Completed(Conclusion::Success));
    let frames = renderer.frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].0.jobs.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn watch_aborts_when_job_listing_is_unauthorized() {
    use doneyet_core::ports::ProviderError;

    let provider = FakeProvider::new(vec![Step0::World(active_world())]);
    provider.script_jobs(2841, Err(ProviderError::Auth));
    let (mut engine, renderer) = watch_engine(provider, config());
    let error = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect_err("an auth failure aborts the watch");
    assert!(
        matches!(
            error,
            doneyet_app::EngineError::Provider(ProviderError::Auth)
        ),
        "{error}"
    );
    assert!(renderer.frames().is_empty());
}

#[tokio::test(start_paused = true)]
async fn cancel_interrupts_job_listing_backoff() {
    use doneyet_core::ports::ProviderError;

    let provider = FakeProvider::new(vec![Step0::World(active_world())]);
    provider.script_jobs(
        2841,
        Err(ProviderError::RateLimited {
            retry_after: Duration::from_secs(30),
        }),
    );
    let shutdown = CancellationToken::new();
    cancel_after(&shutdown, Duration::from_millis(1));
    let (mut engine, renderer) = watch_engine_with(provider, config(), shutdown);
    let started = tokio::time::Instant::now();
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, WatchOutcome::Interrupted);
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(renderer.frames().is_empty());
}

#[tokio::test(start_paused = true)]
async fn rate_limited_annotations_back_off_and_the_frame_still_renders() {
    use doneyet_core::ports::ProviderError;

    let provider = FakeProvider::new(vec![Step0::World(failed_world())]);
    provider.script_annotations_result(
        2,
        Err(ProviderError::RateLimited {
            retry_after: Duration::from_secs(10),
        }),
    );
    let (mut engine, renderer) = watch_engine(provider, config());
    let started = tokio::time::Instant::now();
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a rate limit must not kill the watch");
    assert_eq!(outcome, WatchOutcome::Completed(Conclusion::Failure));
    assert!(started.elapsed() >= Duration::from_secs(10));
    let frames = renderer.frames();
    assert_eq!(frames.len(), 1);
    assert!(frames[0].0.annotations.is_empty());
}

#[tokio::test(start_paused = true)]
async fn cancel_interrupts_annotation_backoff() {
    use doneyet_core::ports::ProviderError;

    let provider = FakeProvider::new(vec![Step0::World(failed_world())]);
    provider.script_annotations_result(
        2,
        Err(ProviderError::RateLimited {
            retry_after: Duration::from_secs(30),
        }),
    );
    let shutdown = CancellationToken::new();
    cancel_after(&shutdown, Duration::from_millis(1));
    let (mut engine, renderer) = watch_engine_with(provider, config(), shutdown);
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, WatchOutcome::Interrupted);
    assert!(renderer.frames().is_empty());
    assert!(renderer.finishes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn failed_log_fetch_keeps_showing_the_previous_tail() {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"compiling\n".to_vec(),
            next_offset: 10,
        }),
    );
    provider.script_log(1, Err("logs down".to_string()));
    let (mut engine, renderer) = watch_engine(provider, logs_config(5));
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a dead log fetch must not kill the watch");
    let frames = renderer.frames();
    assert_eq!(log_lines(&frames[0].0), ["compiling"]);
    assert_eq!(log_lines(&frames[1].0), ["compiling"]);
}

#[tokio::test(start_paused = true)]
async fn failed_refetch_of_a_replaced_log_drops_the_stale_tail() {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"hello\n".to_vec(),
            next_offset: 6,
        }),
    );
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: Vec::new(),
            next_offset: 0,
        }),
    );
    provider.script_log(1, Err("logs down".to_string()));
    let handle = provider.handle();
    let (mut engine, renderer) = watch_engine(provider, logs_config(20));
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("a dead log refetch must not kill the watch");
    assert_eq!(outcome, WatchOutcome::Completed(Conclusion::Success));
    let frames = renderer.frames();
    assert_eq!(log_lines(&frames[0].0), ["hello"]);
    assert!(log_lines(&frames[1].0).is_empty());
    assert_eq!(handle.log_calls(), vec![(1, 0), (1, 6), (1, 0)]);
}

#[tokio::test(start_paused = true)]
async fn log_grep_keeps_only_matching_lines() {
    use doneyet_core::ports::LogChunk;

    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"warning: unused\ncompiling\nwarning: dead code\n".to_vec(),
            next_offset: 44,
        }),
    );
    let (mut engine, renderer) = watch_engine(
        provider,
        WatchConfig {
            log_grep: Some("warning".to_string()),
            ..logs_config(5)
        },
    );
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    assert_eq!(
        log_lines(&renderer.frames()[0].0),
        ["warning: unused", "warning: dead code"]
    );
}

#[tokio::test(start_paused = true)]
async fn workflow_stats_survive_a_failed_past_jobs_fetch() {
    use doneyet_core::ports::ProviderError;

    let history = vec![
        common::run_with(2841, Phase::InProgress),
        common::run_with(2840, Phase::Done(Conclusion::Success)),
    ];
    let provider = FakeProvider::with_history(
        vec![Step0::World(active_world()), Step0::World(terminal_world())],
        history,
    );
    provider.script_jobs(
        2840,
        Err(ProviderError::Transport("connection reset".to_string())),
    );
    let frames = watch_to_end(provider).await.frames();
    let stats = frames[0]
        .0
        .stats
        .as_ref()
        .expect("run durations still give stats");
    assert!(stats.samples() > 0);
    assert!(!stats.has_job_history());
}

struct HideLogsWhileFetching {
    inner: FakeProvider,
    toggle: doneyet_app::LogToggle,
    hide_on_call: usize,
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl doneyet_core::ports::RunSource for HideLogsWhileFetching {
    async fn list_runs(
        &self,
        query: &RunsQuery,
    ) -> Result<doneyet_core::model::RunsPage, doneyet_core::ports::ProviderError> {
        self.inner.list_runs(query).await
    }

    async fn get_run(
        &self,
        run_id: u64,
    ) -> Result<doneyet_core::model::WorkflowRun, doneyet_core::ports::ProviderError> {
        self.inner.get_run(run_id).await
    }

    async fn list_jobs(
        &self,
        run_id: u64,
    ) -> Result<Vec<doneyet_core::model::Job>, doneyet_core::ports::ProviderError> {
        self.inner.list_jobs(run_id).await
    }
}

#[async_trait::async_trait]
impl doneyet_core::ports::LogSource for HideLogsWhileFetching {
    async fn job_logs(&self, job_id: u64) -> Result<Vec<u8>, doneyet_core::ports::ProviderError> {
        self.inner.job_logs(job_id).await
    }

    async fn job_logs_from(
        &self,
        job_id: u64,
        offset: u64,
    ) -> Result<doneyet_core::ports::LogChunk, doneyet_core::ports::ProviderError> {
        let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if call == self.hide_on_call {
            self.toggle.flip();
        }
        self.inner.job_logs_from(job_id, offset).await
    }
}

impl doneyet_core::ports::GraphSource for HideLogsWhileFetching {}

#[async_trait::async_trait]
impl doneyet_core::ports::AnnotationSource for HideLogsWhileFetching {
    async fn list_annotations(
        &self,
        job_id: u64,
    ) -> Result<Vec<Annotation>, doneyet_core::ports::ProviderError> {
        self.inner.list_annotations(job_id).await
    }
}

#[tokio::test(start_paused = true)]
async fn logs_hidden_during_a_failed_fetch_are_not_shown() {
    use doneyet_core::ports::LogChunk;

    let inner = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    inner.script_log(
        1,
        Ok(LogChunk {
            bytes: b"compiling\n".to_vec(),
            next_offset: 10,
        }),
    );
    inner.script_log(1, Err("logs down".to_string()));
    let toggle = doneyet_app::LogToggle::new(true);
    let provider = HideLogsWhileFetching {
        inner,
        toggle: toggle.clone(),
        hide_on_call: 1,
        calls: std::sync::atomic::AtomicUsize::new(0),
    };
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        WatchConfig {
            log_toggle: Some(toggle),
            ..logs_config(5)
        },
        CancellationToken::new(),
    );
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    let frames = renderer.frames();
    assert_eq!(log_lines(&frames[0].0), ["compiling"]);
    assert!(log_lines(&frames[1].0).is_empty(), "hidden mid-fetch");
}

#[test]
fn dash_outcome_exit_codes() {
    use doneyet_app::DashOutcome;

    assert_eq!(DashOutcome::Interrupted.exit_code(), 130);
    assert_eq!(DashOutcome::TimedOut.exit_code(), 2);
}

#[tokio::test(start_paused = true)]
async fn watch_times_out_during_rate_limit_backoff() {
    let provider = FakeProvider::new(vec![Step0::RateLimited(Duration::from_secs(30))]);
    let (mut engine, renderer) = watch_engine(
        provider,
        WatchConfig {
            timeout: Some(Duration::from_secs(5)),
            ..config()
        },
    );
    let started = tokio::time::Instant::now();
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("timing out is not an error");
    assert_eq!(outcome, WatchOutcome::TimedOut);
    assert!(started.elapsed() >= Duration::from_secs(5));
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "the deadline must cut the backoff short, elapsed {:?}",
        started.elapsed()
    );
    assert!(renderer.frames().is_empty());
}

#[tokio::test(start_paused = true)]
async fn cancel_interrupts_job_listing_transport_retry() {
    use doneyet_core::ports::ProviderError;

    let provider = FakeProvider::new(vec![Step0::World(active_world())]);
    provider.script_jobs(
        2841,
        Err(ProviderError::Transport("connection reset".to_string())),
    );
    let shutdown = CancellationToken::new();
    cancel_after(&shutdown, Duration::from_millis(1));
    let (mut engine, renderer) = watch_engine_with(provider, config(), shutdown);
    let outcome = engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("cancel is not an error");
    assert_eq!(outcome, WatchOutcome::Interrupted);
    assert!(renderer.frames().is_empty());
}

#[tokio::test(start_paused = true)]
async fn unavailable_history_still_watches_without_stats() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ])
    .without_history();
    let frames = watch_to_end(provider).await.frames();
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|(world, _)| world.stats.is_none()));
}

fn graph() -> doneyet_core::graph::JobGraph {
    doneyet_core::graph::JobGraph {
        nodes: vec![doneyet_core::graph::GraphNode {
            key: "build".to_string(),
            name: "build".to_string(),
            needs: Vec::new(),
        }],
    }
}

async fn watch_graph(provider: FakeProvider) -> (Vec<doneyet_core::model::World>, Vec<u64>) {
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        config(),
        CancellationToken::new(),
    );
    engine
        .watch(WatchTarget::Run(2841))
        .await
        .expect("watch succeeds");
    let worlds = renderer
        .frames()
        .into_iter()
        .map(|(world, _)| world)
        .collect();
    (worlds, handle.graph_calls())
}

#[tokio::test(start_paused = true)]
async fn the_job_graph_is_read_once_per_run_and_kept_in_every_frame() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_graph(Ok(Some(graph())));
    let (worlds, calls) = watch_graph(provider).await;
    assert_eq!(calls.len(), 1, "fetched once, not every poll");
    assert!(worlds.iter().all(|world| world.graph == Some(graph())));
}

#[tokio::test(start_paused = true)]
async fn a_failed_graph_read_never_stops_the_watch_and_is_not_retried() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_graph(Err(ProviderError::NotFound("workflow file".to_string())));
    let (worlds, calls) = watch_graph(provider).await;
    assert_eq!(calls.len(), 1);
    assert!(worlds.iter().all(|world| world.graph.is_none()));
}

#[tokio::test(start_paused = true)]
async fn a_transport_blip_reading_the_graph_is_retried_next_poll() {
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(active_world()),
        Step0::World(terminal_world()),
    ]);
    provider.script_graph(Err(ProviderError::Transport("reset".to_string())));
    provider.script_graph(Ok(Some(graph())));
    let (worlds, calls) = watch_graph(provider).await;
    assert_eq!(calls.len(), 2);
    assert!(worlds[0].graph.is_none());
    assert_eq!(worlds[2].graph, Some(graph()));
}

#[tokio::test(start_paused = true)]
async fn running_jobs_wait_for_logs_a_provider_serves_only_once_they_finish() {
    use doneyet_core::model::JobLog;
    use doneyet_core::ports::LogChunk;

    let failed = Phase::Done(Conclusion::Failure);
    let provider = FakeProvider::new(vec![
        Step0::World(active_world()),
        Step0::World(world(
            Phase::InProgress,
            vec![job(1, "build", failed.clone())],
        )),
        Step0::World(world(failed.clone(), vec![job(1, "build", failed)])),
    ])
    .with_logs_only_when_done();
    provider.script_log(
        1,
        Ok(LogChunk {
            bytes: b"error: boom\n".to_vec(),
            next_offset: 12,
        }),
    );
    let handle = provider.handle();
    let renderer = RecordingRenderer::default();
    let mut engine = WatchEngine::new(
        repo(),
        Box::new(provider),
        Box::new(renderer.clone()),
        Box::new(NoopPushSource),
        logs_config(5),
        CancellationToken::new(),
    );
    engine.watch(WatchTarget::Run(2841)).await.expect("watch");
    let frames = renderer.frames();
    assert_eq!(
        frames[0].0.job_logs,
        vec![JobLog {
            job_id: 1,
            lines: Vec::new(),
            pending: true,
        }],
        "a running job says its log comes later"
    );
    assert_eq!(
        frames[1].0.job_logs[0].lines,
        vec!["error: boom".to_string()]
    );
    assert!(!frames[1].0.job_logs[0].pending);
    assert_eq!(
        handle.log_calls(),
        vec![(1, 0), (1, 12)],
        "the log is asked for once the job has finished, never while it runs"
    );
}
