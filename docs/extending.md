# Extending doneyet

doneyet is built as ports and adapters. The engine in `doneyet-app` only talks
to traits defined in `doneyet-core::ports`; everything that knows about a
particular CI service, terminal or look lives behind one of them. This page
describes each extension point, what the engine expects from it, and how to
add a new one.

| You want to add…               | Implement                                 | Lives in                                    |
|--------------------------------|-------------------------------------------|---------------------------------------------|
| a CI/CD service (CircleCI, …)  | the provider ports + a `ProviderAdapter`  | a new `doneyet-<name>` crate in `crates/providers/<name>/` + `crates/doneyet-cli/src/provider/<name>.rs` |
| instant refresh from a service | `PushSource`                              | the provider's crate                        |
| a new output (TUI, web, …)     | `Renderer` (and `BoardSink` for `dash`)   | `doneyet-ux` or a new frontend crate        |
| a look                         | a `Theme` value (data, not a trait)       | `crates/doneyet-ux/src/theme/builtin/` or a JSON file |
| a way to arrange jobs          | `JobLayout`                               | `crates/doneyet-ux/src/layout/builtin/`     |

Dependency direction is fixed: `cli → app / ux / providers → core`. Core has
no I/O dependencies, so ports only use core's model types.

## The domain model

All ports speak `doneyet_core::model`:

- `WorkflowRun` — one execution of a pipeline: `id`, `run_number`, `name`,
  `display_title`, `head_branch`, `head_sha`, `event`, `phase`, `actor`,
  `html_url`, timestamps.
- `Job` — a unit inside a run, with ordered `steps: Vec<Step>`.
- `Phase` — `Queued`, `Waiting`, `InProgress`, `Done(Conclusion)`, or
  `Other(String)` for states the provider has that doneyet doesn't model.
- `Conclusion` — `Success`, `Failure`, `Cancelled`, `Skipped`, `TimedOut`,
  `StartupFailure`, `ActionRequired`, `Neutral`, `Stale`, `Other(String)`.
  The exit code is derived from it (0 pass, 1 fail, 2 cancelled/timed out).
- `Annotation` — a file/line message attached to a job.
- `RepoRef` — `owner/name`. Map the service's project identifier onto it.

Ids are `u64`. If the service uses strings or UUIDs, keep a stable mapping
inside the provider (act numbers jobs in the order it first sees them).

## Providers

A provider is the set of traits the engine reads runs through. Implement them
on one type; `PipelineProvider` is a blanket aggregate you get for free.

### `RunSource` (required)

| Method | Contract |
|--------|----------|
| `list_runs(&RunsQuery)` | Runs for `query.repo`, **newest first**, at most `limit`. Honour `branch`, `head_sha` and `event` filters when set. `watch` with no run id takes the first entry. |
| `get_run(id)` | The run with that id, or `ProviderError::NotFound`. |
| `list_jobs(run_id)` | Every job of that run, each with `run_id` set to it, unique `id`s, steps ordered by `number`. Include queued jobs so they render before they start. |

### `LogSource` (required)

| Method | Contract |
|--------|----------|
| `logs_while_running()` | Whether a running job's log can be read before the job finishes. Defaults to `true`; return `false` when the service doesn't stream a running job's log (GitHub answers 404, or a copy minutes old that doesn't grow). The engine then skips running jobs, shows a gray `logs when the job finishes` under them, and reads each log once its job has finished. |
| `job_logs(job_id)` | The job's whole log so far, raw bytes. |
| `job_logs_from(job_id, offset)` | Bytes from `offset` on, plus `next_offset` to pass next time. The default slices `job_logs`; override it when the service can serve ranges. |

### `AnnotationSource` (required)

`list_annotations(job_id)` returns that job's annotations, each with
`job_id` set to it. Return an empty list if the service has none.

### `PullRequestSource` (required by the aggregate)

`pr_head_sha(number)` returns the head commit of a pull/merge request. A
service without them returns an error saying so; the CLI refuses `--pr`
before it is ever called (see `Feature` below).

### `GraphSource` (required by the aggregate, default provided)

`job_graph(&run)` returns which job waits for which (`JobGraph`: one
`GraphNode` per job of the pipeline definition with its `key`, the `name` the
run's jobs carry, and the keys it `needs`). The engine reads it once per run
and puts it on `World::graph`; layouts use it to show stages. Write
`impl GraphSource for MyProvider {}` to keep the default, `Ok(None)`, and jobs
show as a flat list. Return `Ok(None)` too when you can't tell for this run;
an error is logged and the run is shown without a graph (`Transport` and
`RateLimited` are retried on the next poll, anything else is not).

A node can stand for several jobs of the run: `JobGraph::node_for` matches a
job named exactly like the node, `name (…)` (a matrix), `name / …` (a
reusable workflow), or a `name` with `${{ … }}` expressions, which match any
text. Nodes without jobs yet are shown as queued. GitHub reads the run's
workflow file at its commit; act reads the workflow files it is running; both
parse them with `doneyet-workflow`.

### `RunWriteSource` (optional)

`rerun(run_id, failed_only)` and `cancel(run_id)`. Only offer it from the
adapter (`Opened::writer`) when the service supports it.

### Errors and what the engine does with them

| `ProviderError` | Engine behaviour |
|-----------------|------------------|
| `Transport(_)` | logged, retried on the next poll; a watch survives it |
| `RateLimited { retry_after }` | backs off for `retry_after` (at least one poll interval, at most 60s; push hints don't cut it short), then retries |
| `Auth` | aborts with exit 4 |
| `NotFound(_)` | aborts with exit 4 (and is what the contract expects for a missing run) |
| `Parse(_)`, `Other(_)` | aborts with exit 4 |

These apply to runs and jobs. Log and annotation fetches never abort a watch:
a failed log fetch keeps showing the previous tail, and failed or rate-limited
annotations are skipped for that frame and fetched again on the next poll.

So: map network blips to `Transport`, never to `Other`.

### `PushSource` (optional)

`wait()` resolves with a `RefreshHint` whenever the provider learns something
changed (a webhook, a file write, a socket message); the engine then polls
immediately instead of waiting for the interval. Returning `Err` marks the
source dead and the engine silently falls back to polling — a push source can
never kill a watch. GitHub's webhook listener and act's file follower are the
two examples.

### Conformance

Every provider must pass the neutral suite in `doneyet-contract`:

```rust
doneyet_contract::neutral::run_neutral_suite(Subject {
    provider: &my_provider,
    repo: repo.clone(),
    run_id: KNOWN_RUN,
    missing_run_id: 999_999,
})
.await;
```

It checks that the run is fetchable and listed, jobs belong to it with unique
ids and ordered steps, log offsets return suffixes, annotations belong to
their job, a graph (if any) has unique keys, needs that exist and a node for
every job, and a missing run is `NotFound`. HTTP providers should test against
wiremock with recorded fixtures (see `crates/providers/github/tests/`); no test may need
the network.

## Provider adapters (CLI)

The ports say how to read runs; an adapter in
`crates/doneyet-cli/src/provider/` says how a user gets to them. Commands
never name a provider — they call `provider::open`, which detects or looks up
the adapter, checks the flags, and hands back an `Opened`.

```rust
#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    fn name(&self) -> &'static str;              // --provider value, `doneyet providers`
    fn about(&self) -> &'static str;             // one line for `doneyet providers`
    fn supports(&self, feature: Feature) -> bool;
    fn claims(&self, target: &Target) -> bool;   // auto-detection
    async fn open(&self, request: OpenRequest<'_>) -> anyhow::Result<Option<Opened>>;
}
```

- **`Target`** is what the user pointed at: `Local(dir)` (also the default:
  the current directory), `Slug(owner/name)`, `Url(..)`, `Stream(file)` or
  `Stdin`.
- **`claims`** decides detection. It is called for each adapter in `ALL`
  order; the first adapter that claims the target *and* supports every
  feature the command needs wins. It runs on a blocking thread, so it may
  shell out (git, ps), but keep it cheap and side-effect free. Claim only
  what is unambiguously yours: a URL on your host, a config file in the
  directory, a stream in your format.
- **`Feature`** lists the capabilities flags depend on: `BranchFilter`
  (`--branch`), `Commits` (`--commit`), `PullRequests` (`--pr`), `RunIds`
  (`--run-id`), `Webhooks` (`--webhook`), `Rerun`, `Cancel`. Return `false`
  for what you can't do and the CLI refuses the flag with
  `--pr isn't available for <name> runs` before calling you.
- **`open`** builds the provider. `OpenRequest` carries the target, the
  common flags, the config file, an optional `Wait` (shutdown token and
  deadline) for providers that must wait for a run to appear, and the webhook
  address/secret when `--webhook` was given. Return `Ok(None)` only when the
  wait was cut short (Ctrl-C or `--timeout`).
- **`Opened`** fields:
  - `repo` — shown on the first line
  - `provider` — `Shared(Arc<dyn PipelineProvider>)`
  - `writer` — `Some` if you implement `RunWriteSource`
  - `push` — an optional `PushSource`
  - `pinned_run` — set when the target *is* one run (an act stream), so
    `watch` follows it instead of asking for the latest
  - `poll` — overrides the poll interval (act polls every second)

To add one: write the module, then add it to `ALL` in
`crates/doneyet-cli/src/provider/mod.rs` at the position its detection should
have. Put more specific adapters first (act claims a directory only while act
is running there, so it sits before GitHub). Add CLI tests in
`crates/doneyet-cli/tests/providers.rs` for what it claims and supports.

## Renderers

```rust
pub trait Renderer: Send {
    fn render(&mut self, world: &World, events: &[DomainEvent]) -> RenderResult<()>;
    fn finish(&mut self, outcome: &Outcome) -> RenderResult<()>;
}
```

- `render` is called after every poll, with the complete current `World`
  (run, jobs, annotations, history stats, log tails) and the `DomainEvent`s
  since the last call (`RunStarted`, `JobCompleted`, `StepFinished`, …),
  which is often empty. Draw from `world`; use `events` for notifications or
  append-only logs. Every call is also an animation tick for spinners.
- `finish` is called exactly once with the final `Outcome`. `TermRenderer`
  uses it to turn the status line at the bottom into the result in place;
  without a previous frame it prints just the result.
- Any `RenderError` is fatal: the watch stops with exit 4.
- The engine must not know what it is talking to. Combine outputs by
  decorating, not branching: `TeeRenderer` writes a recording and forwards to
  the inner renderer. `TermRenderer` (terminal) and `JsonlRenderer`
  (`--format json`) are the built-in ones.
- `dash` draws a page of runs through `BoardSink::render_page(&RunsPage)`
  instead.

### Job layouts

`TermRenderer` draws every frame through a `JobLayout`, which owns the whole
frame, from the first line to the status line:

```rust
pub trait JobLayout: Send + Sync {
    fn name(&self) -> &'static str;   // --layout value, `doneyet layouts`
    fn about(&self) -> &'static str;  // one line for `doneyet layouts`
    fn draw(&self, view: &JobView) -> Vec<String>;
}
```

`draw` returns every line, each at most `view.width()` wide; the width and
height are read for every frame, so they follow a resized window. When the frame
is redrawn in place on a terminal, `view.height()` is the most lines it may
have; a taller frame is cut in the middle (`… 12 more lines`), so a layout
whose graph wouldn't fit draws a shorter one instead, as `boxes` falls back
to `columns`. It is `None` when height doesn't matter (pipes, recordings).
The `JobView`
has the world, the `graph()` (`None` when the provider doesn't know it), the
jobs grouped into `stages()` (each a list of `Slot`s: a job, its node, or a
node with no job yet; one stage of every job without a graph), and the shared
parts the built-in layouts are made of: `header()` and `status()` (the first
and last lines), `list()` (rows for every job), `tree(rows)` (the usual job
tree with steps, logs and annotations, from `Row::job(job, note)` and
`Row::gap()`), `job(slot)` (a queued stand-in for a node without jobs),
`cell(job, max, with_duration)` (a compact `glyph name duration`),
`node_done(key)`, `detailed()` and `dim(text)`. Using them keeps a layout
looking like the others; none is required. A layout that doesn't fit, or
needs a graph the run lacks, draws another layout's frame: `columns` falls
back to `Stages.draw(view)`.

To add one, create `crates/doneyet-ux/src/layout/builtin/<name>.rs` exporting
`BUILTIN` (see `stages.rs`) and add it to `ALL` in `builtin/mod.rs`. The first
entry is the default; `--layout`, the `g` key's cycle order and
`doneyet layouts` follow from the list. Add a golden snapshot for it.

Terminal output is checked with golden snapshots in
`crates/doneyet-ux/tests/snapshots/`; regenerate them with
`UPDATE_SNAPSHOTS=1 cargo nextest run -p doneyet-ux`, never by hand.

## Themes

A theme is plain data (`doneyet_ux::Theme`, serde-serializable), not a trait.
Renderers read it; the engine and providers never see it.

| Field | Type | Meaning |
|-------|------|---------|
| `glyphs` | `GlyphSet` | one character per phase/conclusion: `queued`, `waiting`, `in_progress`, `success`, `failure`, `cancelled`, `skipped`, `timed_out`, `startup_failure`, `action_required`, `neutral`, `stale`, `unknown_conclusion`, `unknown_phase` |
| `ink` | `PhaseInk` | a `Pen` per phase/conclusion, same keys as `glyphs` |
| `bar` | `BarStyle` | progress bar `width`, `filled` and `empty` characters |
| `tree` | `TreeGlyphs` | `branch` (├), `last` (└) and `dash` (─) for the job/step tree |
| `connector` | char | the vertical line continuing a branch (│) |
| `graph` | `GraphGlyphs` | `lines`: the columns and boxes layouts' eleven line characters in the order `─│┌┐└┘├┤┬┴┼` |
| `emphasis` | `Pen` | the repo name on the first line |
| `title_separator` | char | between the parts of the first line: repo, workflow, title, run number (`·` in default, `›` in classic) |
| `no_duration` | char | shown where a duration is unknown (—) |
| `annotation`, `annotation_glyph` | `Pen`, char | annotation lines |
| `spinner` | string | frames replacing `in_progress`, one per redraw; empty for a static glyph |
| `rainbow` | `[InkColor]` | colours cycled over filled bar cells, rippling each redraw; empty for none |

A `Pen` is `{ color, bold, dimmed }`; an `InkColor` is one of the 16 ANSI
names (`Red`, `BrightBlue`, …) or `Rgb(r, g, b)`.

Rules the theme tests enforce for built-ins, and worth keeping for your own:
every outcome must be distinguishable **without colour** (`--no-color`, logs,
colour-blind users), and no spinner frame may equal the queued or a finished
glyph.

### A built-in theme

Create `crates/doneyet-ux/src/theme/builtin/<name>.rs`:

```rust
use super::BuiltinTheme;
use crate::theme::{BarStyle, InkColor, Pen, Theme};

pub const BUILTIN: BuiltinTheme = BuiltinTheme {
    name: "gruvbox",
    build: theme,
};

pub fn theme() -> Theme {
    Theme {
        bar: BarStyle { width: 12, filled: '■', empty: '·' },
        emphasis: Pen::bold_colored(InkColor::Rgb(250, 189, 47)),
        ..super::default::theme()
    }
}
```

then add `pub mod <name>;` and `<name>::BUILTIN` to `ALL` in
`builtin/mod.rs`. The name list, `doneyet themes`, `--theme random` and the
golden snapshots all follow from `ALL`; regenerate the goldens.

### A theme file

`--theme path/to/theme.json` (or `theme = "…"` in the config) loads the same
structure from JSON. Every field is optional; missing ones take the `classic`
theme's values. Characters are one-character strings; colours are
`"Green"` or `{ "Rgb": [255, 85, 85] }`:

```json
{
  "glyphs": { "success": "✔", "failure": "✘", "in_progress": "◉" },
  "ink": {
    "success": { "color": "Green", "bold": true },
    "failure": { "color": { "Rgb": [255, 85, 85] } }
  },
  "bar": { "width": 10, "filled": "■", "empty": "·" },
  "tree": { "branch": "├", "last": "└", "dash": "─" },
  "spinner": "◌◎◉◎"
}
```
