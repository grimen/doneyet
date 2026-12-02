pub mod engine;

pub use engine::{
    BoardSink, ChannelPushSource, CommitWatchEngine, DEFAULT_LOG_TAIL, DashConfig, DashEngine,
    DashOutcome, EXPANDED_LOG_TAIL, EngineError, LogToggle, NoopPushSource, WatchConfig,
    WatchEngine, WatchOutcome, WatchTarget, aggregate_conclusion,
};
