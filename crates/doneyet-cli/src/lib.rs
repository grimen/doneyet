pub mod completions;
pub mod config;
mod dash_json;
mod hooks;
pub mod keys;
pub mod notify;
pub mod provider;
pub mod repo;

use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use doneyet_app::{
    BoardSink, ChannelPushSource, DashConfig, DashEngine, WatchConfig, WatchEngine, WatchOutcome,
    WatchTarget,
};
use doneyet_core::model::{Phase, RunsPage, RunsQuery, World};
use doneyet_core::ports::{AnnotationSource, GraphSource, PullRequestSource, Renderer, RunSource};
use doneyet_ux::{TermRenderer, stdout_color};
use std::process::ExitCode;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Parser)]
#[command(
    name = "doneyet",
    version,
    about = "doneyet — watch a CI/CD run, exit when it's done"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum OutFormat {
    Term,
    Json,
}

const TARGET_HELP: &str = "Where the runs are: OWNER/NAME, a repository URL, a directory, an `act --json` file, or - for stdin; defaults to the current directory, and the provider is detected from it (see `doneyet providers`)";

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Watch the latest matching run live
    Watch {
        #[arg(value_name = "TARGET", help = TARGET_HELP)]
        repo: Option<String>,
        #[arg(short, long)]
        branch: Option<String>,
        #[arg(long)]
        commit: Option<String>,
        #[arg(
            long,
            conflicts_with_all = ["commit", "branch", "run_id"],
            help = "Watch every run of pull request N"
        )]
        pr: Option<u64>,
        #[arg(
            long,
            conflicts_with_all = ["commit", "branch"],
            help = "Watch the run with this id instead of the latest matching run"
        )]
        run_id: Option<u64>,
        #[arg(
            long,
            help = "Poll interval in seconds (defaults to the configured value or 3)"
        )]
        interval: Option<u64>,
        #[arg(
            long,
            help = "Give up after N seconds and exit 2 (default: watch until done)"
        )]
        timeout: Option<u64>,
        #[arg(
            long,
            requires = "webhook_secret",
            help = "Listen for GitHub webhook pushes on ADDR (e.g. 127.0.0.1:4567)"
        )]
        webhook: Option<String>,
        #[arg(
            long,
            requires = "webhook",
            help = "Secret used to validate X-Hub-Signature-256"
        )]
        webhook_secret: Option<String>,
        #[arg(long, help = "Record every rendered frame to PATH as JSONL")]
        record: Option<String>,
        #[arg(
            long,
            num_args = 0..=1,
            default_missing_value = "1",
            help = "Show a rolling tail of the last N log lines of in-progress and failed jobs (default 1)"
        )]
        logs: Option<usize>,
        #[arg(
            long,
            requires = "logs",
            help = "Show only tailed log lines containing PATTERN (substring)"
        )]
        grep: Option<String>,
        #[arg(
            long,
            help = "Watch only jobs whose name contains NAME (case-sensitive substring)"
        )]
        job: Option<String>,
        #[arg(
            long,
            help = "Fire a desktop notification (notify-send) when the run finishes"
        )]
        notify: bool,
        #[arg(
            long,
            help = "Run a shell command when the watch finishes with a passing run"
        )]
        on_success: Option<String>,
        #[arg(
            long,
            help = "Run a shell command when the watch finishes with a failing run"
        )]
        on_failure: Option<String>,
        #[arg(
            long,
            value_enum,
            default_value_t = OutFormat::Term,
            help = "Output format: term renders a live view, json emits JSONL records to stdout"
        )]
        format: OutFormat,
        #[command(flatten)]
        common: Box<CommonArgs>,
    },
    /// Live table of recent runs until quit
    Dash {
        #[arg(value_name = "TARGET", help = TARGET_HELP)]
        repo: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
        #[arg(short, long)]
        branch: Option<String>,
        #[arg(long)]
        event: Option<String>,
        #[arg(long, help = "Only show runs for this commit SHA")]
        commit: Option<String>,
        #[arg(
            long,
            help = "Emit one JSON line per polled page; skips the interactive dashboard"
        )]
        json: bool,
        #[arg(
            long,
            help = "Poll interval in seconds (defaults to the configured value or 5)"
        )]
        interval: Option<u64>,
        #[arg(
            long,
            help = "Give up after N seconds and exit 2 (default: run until quit)"
        )]
        timeout: Option<u64>,
        #[command(flatten)]
        common: CommonArgs,
    },
    /// List recent runs
    Runs {
        #[arg(value_name = "TARGET", help = TARGET_HELP)]
        repo: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
        #[arg(short, long)]
        branch: Option<String>,
        #[arg(long)]
        event: Option<String>,
        #[command(flatten)]
        common: CommonArgs,
    },
    /// Inspect a single run
    Run {
        run_id: u64,
        #[arg(
            long,
            value_name = "TARGET", help = TARGET_HELP
        )]
        repo: Option<String>,
        #[arg(
            long,
            num_args = 0..=1,
            default_missing_value = "20",
            help = "Print the last N log lines of failed jobs (default 20)"
        )]
        logs_failed: Option<usize>,
        #[command(flatten)]
        common: CommonArgs,
    },
    /// Rerun a run (all jobs, or only the failed ones)
    Rerun {
        run_id: u64,
        #[arg(
            long,
            help = "Rerun only the failed jobs instead of every job in the run"
        )]
        failed_only: bool,
        #[arg(
            long,
            value_name = "TARGET", help = TARGET_HELP
        )]
        repo: Option<String>,
        #[command(flatten)]
        common: CommonArgs,
    },
    /// Cancel an in-progress run
    Cancel {
        run_id: u64,
        #[arg(
            long,
            value_name = "TARGET", help = TARGET_HELP
        )]
        repo: Option<String>,
        #[command(flatten)]
        common: CommonArgs,
    },
    /// Replay a recorded session (--record) offline
    Replay {
        path: String,
        #[arg(long, help = "Replay at the recorded wall-clock pace")]
        realtime: bool,
        #[command(flatten)]
        common: CommonArgs,
    },
    /// Inspect or initialize the config file
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// List the built-in themes (use one with --theme NAME)
    Themes,
    /// List the run providers (detected from the target, or pick one with --provider NAME)
    Providers,
    /// List the job layouts (pick one with --layout NAME, cycle them with g)
    Layouts,
    /// Generate shell completions
    Completions {
        shell: clap_complete::Shell,
        #[arg(
            long,
            help = "Write the completion file into the completions directory and print the enable instructions (default: print the script to stdout)"
        )]
        install: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print the effective config path
    Path,
    /// Write a default config file
    Init {
        #[arg(long, help = "Overwrite an existing config file")]
        force: bool,
    },
}

#[derive(Debug, Args)]
pub struct CommonArgs {
    #[arg(
        long,
        env = "DONEYET_PROVIDER",
        help = "Where runs come from (see `doneyet providers`); detected from the target when omitted"
    )]
    pub provider: Option<String>,
    #[arg(
        long,
        help = "GitHub API base URL (defaults to the configured value or api.github.com)"
    )]
    pub api_base: Option<String>,
    #[arg(long, env = "DONEYET_TOKEN")]
    pub token: Option<String>,
    #[arg(long)]
    pub no_color: bool,
    #[arg(long)]
    pub width: Option<usize>,
    #[arg(
        long,
        help = "Render theme: a built-in name (see `doneyet themes`), `random`, or path to a JSON theme file"
    )]
    pub theme: Option<String>,
    #[arg(
        long,
        value_name = "LAYOUT",
        value_parser = doneyet_ux::layout::parse_layout,
        help = "How jobs are arranged when their graph is known (see `doneyet layouts`; `g` cycles them while watching)"
    )]
    pub layout: Option<&'static dyn doneyet_ux::JobLayout>,
}

fn resolve_layout(
    common: &CommonArgs,
    config: &config::Config,
) -> anyhow::Result<doneyet_ux::LayoutSwitch> {
    let layout = match (common.layout, &config.layout) {
        (Some(layout), _) => layout,
        (None, Some(name)) => doneyet_ux::layout::parse_layout(name)
            .map_err(|error| anyhow::anyhow!("config: {error}"))?,
        (None, None) => return Ok(doneyet_ux::LayoutSwitch::default()),
    };
    Ok(doneyet_ux::LayoutSwitch::new(layout))
}

fn resolve_theme(
    common: &CommonArgs,
    config: &config::Config,
) -> anyhow::Result<doneyet_ux::Theme> {
    let mut spec = config.theme_or(common.theme.clone());
    if spec == doneyet_ux::theme::RANDOM_THEME {
        spec = doneyet_ux::theme::pick_random_theme().to_string();
        eprintln!("doneyet: random theme: {spec}");
    }
    doneyet_ux::load_theme(&spec).map_err(|error| anyhow::anyhow!("{error}"))
}

const KNOWN_SUBCOMMANDS: [&str; 16] = [
    "watch",
    "providers",
    "layouts",
    "runs",
    "run",
    "rerun",
    "cancel",
    "dash",
    "config",
    "completions",
    "themes",
    "help",
    "--help",
    "-h",
    "--version",
    "-V",
];

pub fn inject_default_subcommand(args: Vec<String>) -> Vec<String> {
    if let Some(first) = args.get(1)
        && (first == "-"
            || (!first.starts_with('-')
                && !KNOWN_SUBCOMMANDS.contains(&first.as_str())
                && (first.contains('/') || std::path::Path::new(first).exists())))
    {
        let mut out = args;
        out.insert(1, "watch".to_string());
        return out;
    }
    args
}

pub fn main() -> ExitCode {
    run(std::env::args().collect())
}

pub fn run(args: Vec<String>) -> ExitCode {
    let cli = Cli::parse_from(inject_default_subcommand(args));
    let runtime = tokio::runtime::Runtime::new().expect("spawn tokio runtime");
    match runtime.block_on(dispatch(cli)) {
        Ok(code) => ExitCode::from((code as i32).clamp(0, 255) as u8),
        Err(error) => {
            eprintln!("doneyet: {error}");
            ExitCode::from(4)
        }
    }
}

async fn dispatch(cli: Cli) -> anyhow::Result<u32> {
    match cli.command {
        Command::Watch {
            repo,
            branch,
            commit,
            pr,
            run_id,
            interval,
            timeout,
            webhook,
            webhook_secret,
            record,
            logs,
            grep,
            job,
            notify,
            on_success,
            on_failure,
            format,
            common,
        } => {
            watch(
                WatchOptions {
                    repo,
                    branch,
                    commit,
                    pr,
                    run_id,
                    interval,
                    timeout,
                    webhook,
                    webhook_secret,
                    record,
                    logs,
                    grep,
                    job,
                    notify,
                    on_success,
                    on_failure,
                    format,
                },
                *common,
            )
            .await
        }
        Command::Dash {
            repo,
            limit,
            branch,
            event,
            commit,
            json,
            interval,
            timeout,
            common,
        } => {
            dash(
                DashOptions {
                    repo,
                    limit,
                    branch,
                    event,
                    commit,
                    json,
                    interval,
                    timeout,
                },
                common,
            )
            .await
        }
        Command::Runs {
            repo,
            limit,
            branch,
            event,
            common,
        } => list_runs(repo, limit, branch, event, common).await,
        Command::Run {
            run_id,
            repo,
            logs_failed,
            common,
        } => inspect_run(run_id, repo, logs_failed, common).await,
        Command::Rerun {
            run_id,
            failed_only,
            repo,
            common,
        } => rerun_run(run_id, failed_only, repo, common).await,
        Command::Cancel {
            run_id,
            repo,
            common,
        } => cancel_run(run_id, repo, common).await,
        Command::Replay {
            path,
            realtime,
            common,
        } => replay_file(path, realtime, common).await,
        Command::Config { command } => config_command(command),
        Command::Providers => {
            for adapter in provider::ALL {
                println!("{:<8} {}", adapter.name(), adapter.about());
            }
            Ok(0)
        }
        Command::Layouts => {
            for name in doneyet_ux::layout::LAYOUT_NAMES {
                if let Some(layout) = doneyet_ux::layout::layout_by_name(name) {
                    println!("{name:<8} {}", layout.about());
                }
            }
            Ok(0)
        }
        Command::Themes => {
            for name in doneyet_ux::BUILTIN_THEMES {
                println!("{name}");
            }
            Ok(0)
        }
        Command::Completions { shell, install } => {
            if install {
                let dir = completions::install_dir()?;
                let file = completions::install(shell, &dir)?;
                println!("doneyet: wrote {}", file.display());
                println!("{}", completions::enable_instruction(shell, &file));
            } else {
                completions::write_script(shell, &mut std::io::stdout());
            }
            Ok(0)
        }
    }
}

fn config_command(command: ConfigCommand) -> anyhow::Result<u32> {
    match command {
        ConfigCommand::Path => {
            println!("{}", config::effective_path()?.display());
            Ok(0)
        }
        ConfigCommand::Init { force } => {
            let path = config::effective_path()?;
            config::write_default(&path, force)?;
            println!("doneyet: wrote {}", path.display());
            Ok(0)
        }
    }
}

async fn replay_file(path: String, realtime: bool, common: CommonArgs) -> anyhow::Result<u32> {
    let config = config::Config::load()?;
    let events = doneyet_ux::read_records(std::path::Path::new(&path))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    if events.is_empty() {
        anyhow::bail!("no records found in {path:?}");
    }
    let mut renderer = TermRenderer::with_theme(
        Box::new(std::io::stdout()),
        resolve_theme(&common, &config)?,
        color_enabled(&common),
        terminal_width(&common),
        Box::new(jiff::Timestamp::now),
    )
    .with_layout(resolve_layout(&common, &config)?)
    .with_size(size_source(common.width));
    let deltas = doneyet_ux::frame_deltas(&events);
    for (index, event) in events.iter().enumerate() {
        if realtime && index > 0 {
            tokio::time::sleep(deltas[index - 1]).await;
        }
        match event {
            doneyet_ux::ReplayEvent::Render {
                world,
                events: frame_events,
                ..
            } => renderer.render(world, frame_events)?,
            doneyet_ux::ReplayEvent::Finish { outcome, .. } => renderer.finish(outcome)?,
        }
    }
    match events.last() {
        Some(doneyet_ux::ReplayEvent::Finish { outcome, .. }) => {
            Ok(outcome.conclusion.exit_code() as u32)
        }
        _ => {
            eprintln!("doneyet: recording has no finish record; exiting 0");
            Ok(0)
        }
    }
}

fn color_enabled(common: &CommonArgs) -> bool {
    !common.no_color && stdout_color()
}

fn terminal_width(common: &CommonArgs) -> usize {
    width_from(common.width, crossterm::terminal::size)
}

fn size_source(width: Option<usize>) -> doneyet_ux::SizeSource {
    Box::new(move || {
        (
            width_from(width, crossterm::terminal::size),
            terminal_height(),
        )
    })
}

fn terminal_height() -> Option<usize> {
    height_from(
        std::io::IsTerminal::is_terminal(&std::io::stdout()),
        crossterm::terminal::size,
    )
}

fn height_from(
    terminal: bool,
    size: impl FnOnce() -> std::io::Result<(u16, u16)>,
) -> Option<usize> {
    size()
        .ok()
        .filter(|_| terminal)
        .map(|(_, rows)| rows as usize)
        .filter(|rows| *rows > 0)
        .map(|rows| rows - 1)
}

fn width_from(
    explicit: Option<usize>,
    size: impl FnOnce() -> std::io::Result<(u16, u16)>,
) -> usize {
    explicit
        .unwrap_or_else(|| size().map_or(100, |(cols, _)| cols as usize))
        .max(40)
}

struct WatchOptions {
    repo: Option<String>,
    branch: Option<String>,
    commit: Option<String>,
    pr: Option<u64>,
    run_id: Option<u64>,
    interval: Option<u64>,
    timeout: Option<u64>,
    webhook: Option<String>,
    webhook_secret: Option<String>,
    record: Option<String>,
    logs: Option<usize>,
    grep: Option<String>,
    job: Option<String>,
    notify: bool,
    on_success: Option<String>,
    on_failure: Option<String>,
    format: OutFormat,
}

fn watch_needs(opts: &WatchOptions) -> Vec<provider::Feature> {
    use provider::Feature;
    let mut needs = Vec::new();
    for (used, feature) in [
        (opts.branch.is_some(), Feature::BranchFilter),
        (opts.commit.is_some(), Feature::Commits),
        (opts.pr.is_some(), Feature::PullRequests),
        (opts.run_id.is_some(), Feature::RunIds),
        (opts.webhook.is_some(), Feature::Webhooks),
    ] {
        if used {
            needs.push(feature);
        }
    }
    needs
}

async fn watch(opts: WatchOptions, common: CommonArgs) -> anyhow::Result<u32> {
    let json = opts.format == OutFormat::Json;
    let board = opts.commit.is_some() || opts.pr.is_some();
    if json && board {
        anyhow::bail!(
            "--format json is only available for run watching (--run-id or the latest run)"
        );
    }
    if opts.timeout.is_some() && board {
        anyhow::bail!("--timeout is only available for run watching (--run-id or the latest run)");
    }
    if opts.job.is_some() && board {
        anyhow::bail!("--job is only available for run watching (--run-id or the latest run)");
    }
    if json && opts.record.is_some() {
        anyhow::bail!("--format json cannot be combined with --record");
    }
    let file_config = config::Config::load()?;
    let notify = file_config.notify_or(opts.notify);
    let shutdown = CancellationToken::new();
    let cancel = shutdown.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            cancel.cancel();
        }
    });
    let deadline = opts
        .timeout
        .map(|secs| tokio::time::Instant::now() + Duration::from_secs(secs));
    let webhook = opts.webhook.clone().zip(opts.webhook_secret.clone());
    let Some((target, opened)) = provider::open(
        opts.repo.as_deref(),
        &common,
        &file_config,
        &watch_needs(&opts),
        Some(provider::Wait {
            shutdown: shutdown.clone(),
            deadline,
        }),
        webhook,
    )
    .await?
    else {
        return Ok(if shutdown.is_cancelled() { 130 } else { 2 });
    };
    let repo = opened.repo.clone();
    let interval = opened
        .poll
        .unwrap_or_else(|| Duration::from_secs(file_config.interval_or(opts.interval, 3).max(1)));
    let (hint_tx, push) = ChannelPushSource::channel();
    if let Some(source) = opened.push {
        tokio::spawn(forward_hints(source, hint_tx.clone()));
    }
    let theme = if json {
        None
    } else {
        Some(resolve_theme(&common, &file_config)?)
    };
    let raw_mode = if json {
        None
    } else {
        keys::RawModeGuard::enable()
    };
    let log_toggle =
        (raw_mode.is_some() && !board).then(|| doneyet_app::LogToggle::new(opts.logs.is_some()));
    let layout = resolve_layout(&common, &file_config)?;
    let banner = raw_mode.as_ref().map(|_| {
        keys::spawn(keys::KeyContext {
            repo: repo.clone(),
            cancel: shutdown.clone(),
            hints: hint_tx.clone(),
            logs: log_toggle.clone(),
            layout: (!board).then(|| layout.clone()),
            color: color_enabled(&common),
        })
    });
    let stdout: Box<dyn std::io::Write + Send> = if raw_mode.is_some() {
        Box::new(doneyet_ux::writer::CrLfWriter::new(std::io::stdout()))
    } else {
        Box::new(std::io::stdout())
    };
    let config = WatchConfig {
        active_interval: interval,
        idle_interval: Duration::from_secs(20).max(interval),
        log_tail: opts.logs,
        log_toggle,
        log_grep: opts.grep,
        job: opts.job.clone(),
        timeout: deadline
            .map(|deadline| deadline.saturating_duration_since(tokio::time::Instant::now())),
    };
    let source = opened.provider;
    let commit_sha = match (opts.commit.clone(), opts.pr) {
        (Some(sha), _) => Some(sha),
        (None, Some(number)) => Some(source.pr_head_sha(number).await?),
        (None, None) => None,
    };
    let outcome = if let Some(sha) = commit_sha {
        let mut view = BoardView {
            redraw: doneyet_ux::InlineRedraw::new(stdout).with_banner(banner),
            theme: theme.unwrap_or_default(),
            color: color_enabled(&common),
            size: size_source(common.width),
            now: Box::new(jiff::Timestamp::now),
            tick: 0,
        };
        let query = RunsQuery {
            repo: repo.clone(),
            branch: opts.branch.clone(),
            head_sha: Some(sha.clone()),
            event: None,
            limit: 20,
        };
        let mut engine =
            doneyet_app::CommitWatchEngine::new(Box::new(source), Box::new(push), config, shutdown);
        let outcome = engine.run(query, &mut view).await?;
        if let WatchOutcome::Completed(conclusion) = &outcome {
            println!(
                "doneyet: all runs for {sha} finished: {}",
                doneyet_ux::format::conclusion_word(conclusion)
            );
        }
        outcome
    } else {
        let watch_target = match opened.pinned_run.or(opts.run_id) {
            Some(id) => WatchTarget::Run(id),
            None => WatchTarget::Latest(RunsQuery {
                repo: repo.clone(),
                branch: provider::default_branch(&target, opts.branch),
                head_sha: None,
                event: None,
                limit: 1,
            }),
        };
        let renderer = run_renderer(
            stdout,
            theme,
            layout,
            banner,
            opts.record.as_deref(),
            &common,
        )?;
        let mut engine = WatchEngine::new(
            repo,
            Box::new(source),
            renderer,
            Box::new(push),
            config,
            shutdown,
        );
        engine.watch(watch_target).await?
    };
    drop(raw_mode);
    Ok(after_watch(
        &outcome,
        notify,
        opts.on_success.as_deref(),
        opts.on_failure.as_deref(),
    ))
}

fn after_watch(
    outcome: &WatchOutcome,
    notify: bool,
    on_success: Option<&str>,
    on_failure: Option<&str>,
) -> u32 {
    if let WatchOutcome::Completed(conclusion) = outcome {
        if notify {
            notify::send(conclusion);
        }
        hooks::run(on_success, on_failure, conclusion);
    }
    outcome.exit_code() as u32
}

async fn forward_hints(
    mut source: Box<dyn doneyet_core::ports::PushSource>,
    to: tokio::sync::mpsc::UnboundedSender<doneyet_core::ports::RefreshHint>,
) {
    while let Ok(hint) = source.wait().await {
        if to.send(hint).is_err() {
            break;
        }
    }
}

fn run_renderer(
    stdout: Box<dyn std::io::Write + Send>,
    theme: Option<doneyet_ux::Theme>,
    layout: doneyet_ux::LayoutSwitch,
    banner: Option<String>,
    record: Option<&str>,
    common: &CommonArgs,
) -> anyhow::Result<Box<dyn Renderer>> {
    let Some(theme) = theme else {
        return Ok(Box::new(doneyet_ux::record::JsonlRenderer::new(stdout)));
    };
    let term = TermRenderer::with_theme(
        stdout,
        theme,
        color_enabled(common),
        terminal_width(common),
        Box::new(jiff::Timestamp::now),
    )
    .with_layout(layout)
    .with_size(size_source(common.width))
    .with_banner(banner);
    Ok(match record {
        Some(path) => Box::new(doneyet_ux::record::TeeRenderer::new(
            Box::new(term),
            std::path::Path::new(path),
        )?),
        None => Box::new(term),
    })
}

struct BoardView {
    redraw: doneyet_ux::InlineRedraw<Box<dyn std::io::Write + Send>>,
    theme: doneyet_ux::Theme,
    color: bool,
    size: doneyet_ux::SizeSource,
    now: Box<dyn Fn() -> jiff::Timestamp + Send>,
    tick: usize,
}

impl BoardSink for BoardView {
    fn render_page(&mut self, page: &RunsPage) -> Result<(), doneyet_core::ports::RenderError> {
        let size = (self.size)();
        let text = doneyet_ux::board_frame_at(
            page,
            &self.theme,
            self.color,
            size.0,
            (self.now)(),
            self.tick,
        );
        self.tick = self.tick.wrapping_add(1);
        self.redraw
            .write_sized(&text, size, self.color)
            .map_err(|error| doneyet_core::ports::RenderError(error.to_string()))
    }
}

struct DashOptions {
    repo: Option<String>,
    limit: u32,
    branch: Option<String>,
    event: Option<String>,
    commit: Option<String>,
    json: bool,
    interval: Option<u64>,
    timeout: Option<u64>,
}

async fn dash(opts: DashOptions, common: CommonArgs) -> anyhow::Result<u32> {
    let config = config::Config::load()?;
    let interval = config.interval_or(opts.interval, 5).max(1);
    let mut needs = Vec::new();
    if opts.branch.is_some() {
        needs.push(provider::Feature::BranchFilter);
    }
    if opts.commit.is_some() {
        needs.push(provider::Feature::Commits);
    }
    let (target, opened) = open_now(opts.repo.as_deref(), &common, &config, &needs).await?;
    let repo = opened.repo.clone();
    let query = RunsQuery {
        repo: repo.clone(),
        branch: match opts.commit {
            Some(_) => opts.branch,
            None => provider::default_branch(&target, opts.branch),
        },
        head_sha: opts.commit,
        event: opts.event,
        limit: opts.limit,
    };
    let provider = opened.provider;
    let (hint_tx, push) = ChannelPushSource::channel();
    let shutdown = CancellationToken::new();
    let cancel = shutdown.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            cancel.cancel();
        }
    });
    let theme = if opts.json {
        None
    } else {
        Some(resolve_theme(&common, &config)?)
    };
    let raw_mode = if opts.json {
        None
    } else {
        keys::RawModeGuard::enable()
    };
    let banner = raw_mode.as_ref().map(|_| {
        keys::spawn(keys::KeyContext {
            repo,
            cancel: shutdown.clone(),
            hints: hint_tx,
            logs: None,
            layout: None,
            color: color_enabled(&common),
        })
    });
    let mut view: Box<dyn BoardSink> = if opts.json {
        Box::new(dash_json::DashJsonSink::new(std::io::stdout()))
    } else {
        let stdout: Box<dyn std::io::Write + Send> = if raw_mode.is_some() {
            Box::new(doneyet_ux::writer::CrLfWriter::new(std::io::stdout()))
        } else {
            Box::new(std::io::stdout())
        };
        Box::new(BoardView {
            redraw: doneyet_ux::InlineRedraw::new(stdout).with_banner(banner),
            theme: theme.unwrap_or_default(),
            color: color_enabled(&common),
            size: size_source(common.width),
            now: Box::new(jiff::Timestamp::now),
            tick: 0,
        })
    };
    let mut engine = DashEngine::new(
        Box::new(provider),
        Box::new(push),
        DashConfig {
            interval: Duration::from_secs(interval),
            timeout: opts.timeout.map(Duration::from_secs),
        },
        shutdown,
    );
    let outcome = engine.run(query, view.as_mut()).await?;
    drop(raw_mode);
    Ok(outcome.exit_code() as u32)
}

async fn list_runs(
    repo_arg: Option<String>,
    limit: u32,
    branch: Option<String>,
    event: Option<String>,
    common: CommonArgs,
) -> anyhow::Result<u32> {
    let config = config::Config::load()?;
    let needs: &[provider::Feature] = if branch.is_some() {
        &[provider::Feature::BranchFilter]
    } else {
        &[]
    };
    let (target, opened) = open_now(repo_arg.as_deref(), &common, &config, needs).await?;
    let provider = opened.provider;
    let query = RunsQuery {
        repo: opened.repo,
        branch: provider::default_branch(&target, branch),
        head_sha: None,
        event,
        limit,
    };
    let page = provider.list_runs(&query).await?;
    println!(
        "{}",
        doneyet_ux::runs_table_with(
            &page,
            &resolve_theme(&common, &config)?,
            color_enabled(&common),
            terminal_width(&common),
            jiff::Timestamp::now()
        )
    );
    Ok(0)
}

async fn inspect_run(
    run_id: u64,
    repo_arg: Option<String>,
    logs_failed: Option<usize>,
    common: CommonArgs,
) -> anyhow::Result<u32> {
    let config = config::Config::load()?;
    let (_, opened) = open_now(repo_arg.as_deref(), &common, &config, &[]).await?;
    let repo = opened.repo;
    let provider = opened.provider;
    let run = provider.get_run(run_id).await?;
    let jobs = provider.list_jobs(run_id).await?;
    let graph = match provider.job_graph(&run).await {
        Ok(graph) => graph,
        Err(error) => {
            eprintln!("doneyet: job graph unavailable ({error}); showing jobs without it");
            None
        }
    };
    let failed_ids: Vec<u64> = jobs
        .iter()
        .filter(|job| job.phase.is_failed())
        .map(|job| job.id)
        .collect();
    let mut annotations = Vec::new();
    for job_id in &failed_ids {
        if let Ok(mut found) = provider.list_annotations(*job_id).await {
            annotations.append(&mut found);
        }
    }
    let world = World {
        repo,
        run,
        jobs,
        annotations,
        stats: None,
        job_logs: Vec::new(),
        graph,
    };
    let color = color_enabled(&common);
    let width = terminal_width(&common);
    let theme = resolve_theme(&common, &config)?;
    let layout = resolve_layout(&common, &config)?;
    println!(
        "{}",
        TermRenderer::frame_text_layout(
            &world,
            &theme,
            color,
            width,
            jiff::Timestamp::now(),
            0,
            layout.get()
        )
    );
    if let Some(tail) = logs_failed {
        print_failed_logs(&provider, &world.jobs, tail).await;
    }
    if let Phase::Done(conclusion) = &world.run.phase {
        return Ok(conclusion.exit_code() as u32);
    }
    Ok(0)
}

async fn rerun_run(
    run_id: u64,
    failed_only: bool,
    repo_arg: Option<String>,
    common: CommonArgs,
) -> anyhow::Result<u32> {
    let config = config::Config::load()?;
    let writer = open_writer(
        repo_arg.as_deref(),
        &common,
        &config,
        provider::Feature::Rerun,
    )
    .await?;
    writer.rerun(run_id, failed_only).await?;
    println!("doneyet: rerun queued for run {run_id}");
    Ok(0)
}

async fn cancel_run(
    run_id: u64,
    repo_arg: Option<String>,
    common: CommonArgs,
) -> anyhow::Result<u32> {
    let config = config::Config::load()?;
    let writer = open_writer(
        repo_arg.as_deref(),
        &common,
        &config,
        provider::Feature::Cancel,
    )
    .await?;
    writer.cancel(run_id).await?;
    println!("doneyet: cancel requested for run {run_id}");
    Ok(0)
}

async fn open_now(
    repo_arg: Option<&str>,
    common: &CommonArgs,
    config: &config::Config,
    needs: &[provider::Feature],
) -> anyhow::Result<(provider::Target, provider::Opened)> {
    provider::open(repo_arg, common, config, needs, None, None)
        .await?
        .context("no run found")
}

async fn open_writer(
    repo_arg: Option<&str>,
    common: &CommonArgs,
    config: &config::Config,
    feature: provider::Feature,
) -> anyhow::Result<std::sync::Arc<dyn doneyet_core::ports::RunWriteSource>> {
    let (_, opened) = open_now(repo_arg, common, config, &[feature]).await?;
    opened.writer.context("this provider can't change runs")
}

async fn print_failed_logs(
    provider: &provider::Shared,
    jobs: &[doneyet_core::model::Job],
    tail: usize,
) {
    use doneyet_core::ports::LogSource;
    for job in jobs.iter().filter(|job| job.phase.is_failed()) {
        println!();
        println!("── logs: {} ──", job.name);
        match provider.job_logs(job.id).await {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let lines: Vec<&str> = text.lines().collect();
                let start = lines.len().saturating_sub(tail);
                for line in &lines[start..] {
                    println!("{line}");
                }
            }
            Err(error) => println!("  (logs unavailable: {error})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doneyet_core::model::RepoRef;

    #[test]
    fn the_size_is_read_afresh_and_the_width_flag_wins() {
        let size = size_source(Some(120));
        assert_eq!(size().0, 120);
        assert_eq!(size(), size(), "read on every call");
    }

    #[test]
    fn the_height_is_the_terminal_rows_less_the_cursor_line_on_a_terminal_only() {
        let unknown = || Err(std::io::Error::other("not a terminal"));
        assert_eq!(height_from(true, || Ok((80, 24))), Some(23));
        assert_eq!(height_from(false, || Ok((80, 24))), None, "piped output");
        assert_eq!(height_from(true, unknown), None);
        assert_eq!(
            height_from(true, || Ok((0, 0))),
            None,
            "a pty without a size"
        );
    }

    #[test]
    fn the_width_comes_from_the_flag_then_the_terminal_then_a_default() {
        let unknown = || Err(std::io::Error::other("not a terminal"));
        let eighty = || Ok((80, 24));
        assert_eq!(width_from(Some(120), eighty), 120);
        assert_eq!(width_from(None, eighty), 80);
        assert_eq!(width_from(None, unknown), 100);
        assert_eq!(width_from(Some(10), unknown), 40, "never narrower than 40");
        assert_eq!(width_from(None, || Ok((20, 24))), 40);
    }
    use doneyet_core::ports::{ProviderError, PushSource, RefreshHint};

    struct Scripted(Vec<Result<RefreshHint, ProviderError>>);

    #[async_trait::async_trait]
    impl PushSource for Scripted {
        async fn wait(&mut self) -> Result<RefreshHint, ProviderError> {
            if self.0.is_empty() {
                std::future::pending().await
            } else {
                self.0.remove(0)
            }
        }
    }

    fn hint(run_id: u64) -> RefreshHint {
        RefreshHint {
            repo: RepoRef {
                owner: "acme".to_string(),
                name: "api".to_string(),
            },
            run_id: Some(run_id),
        }
    }

    #[tokio::test]
    async fn a_dead_push_source_stops_forwarding_without_closing_the_channel() {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let source = Scripted(vec![
            Ok(hint(1)),
            Err(ProviderError::Other("webhook server stopped".to_string())),
            Ok(hint(2)),
        ]);
        forward_hints(Box::new(source), sender.clone()).await;
        assert_eq!(receiver.try_recv().expect("forwarded").run_id, Some(1));
        assert!(receiver.try_recv().is_err());
        assert!(sender.send(hint(3)).is_ok(), "polling hints still flow");
    }

    #[tokio::test]
    async fn forwarding_stops_once_nobody_listens() {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        drop(receiver);
        let source = Scripted(vec![Ok(hint(1))]);
        tokio::time::timeout(
            Duration::from_secs(5),
            forward_hints(Box::new(source), sender),
        )
        .await
        .expect("returns instead of waiting for more hints");
    }
}
