# doneyet

> Is it done yet? `doneyet` watches your CI/CD run and exits when it is.

[![CI](https://github.com/grimen/doneyet/actions/workflows/ci.yml/badge.svg)](https://github.com/grimen/doneyet/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/grimen/doneyet)](https://github.com/grimen/doneyet/releases/latest)

A realtime, colorful terminal watcher for CI/CD workflow runs — GitHub Actions
and local [act](https://nektosact.com) runs today, other providers tomorrow.

## Install

From a release (Linux x86_64 or aarch64, glibc or musl):

```
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/grimen/doneyet/releases/latest/download/doneyet-cli-installer.sh | sh
```

Or from source: `cargo install --git https://github.com/grimen/doneyet doneyet-cli`.

Via Homebrew:

```
brew tap grimen/doneyet && brew install doneyet
```

## Usage

```
doneyet                 # watch the latest run of this checkout (or the act run going on here)
doneyet acme/api        # watch the latest run live (alias for `doneyet watch`)
doneyet runs acme/api   # list recent runs
doneyet run 2841        # inspect one run — failed jobs show their annotations
doneyet run 2841 --logs-failed [N]   # …and the last N log lines of failed jobs
```

Exit code equals the run conclusion: `0` pass, `1` fail, `2` cancelled/timeout,
`130` interrupted, `4` error (auth, transport, bad config).

Every command takes a target: `OWNER/NAME`, a repository URL, a directory, an
`act --json` file, or `-` for stdin. Without one it uses the current directory,
and the provider is detected from the target (see [Providers](#providers)).
For a directory the repo comes from its `origin` remote and the branch filter
defaults to its checked-out branch. Naming a repo explicitly, or watching a
commit or PR, skips branch detection; `-b` always wins.

The view puts the run on the first line (`acme/api · ci.yml · fix login ·
#42`), the jobs as a tree below it, and the status at the bottom (`◎
in_progress  28s (~2s left)`). When the run ends, that bottom line turns into
the result (`● success  30s`) in place.

When the provider knows which job waits for which (GitHub reads `needs:` from
the run's workflow file; act reads the files it runs), jobs are arranged by
layout. `--layout NAME` (or `layout = "…"` in the config) picks one,
`doneyet layouts` lists them, and `g` switches between them while watching:

```
stages (default)
├─ ● lint        8s ••
├─ ● build      11s •••
┆
├─ ◎ test (linux) 9s ••
┆
└─ ○ deploy       —  waits for test

columns
┆
┆  ● lint  8s ────────────────────────┬── ○ deploy
┆  ● build  11s ─┬── ◎ test (linux)  9s ─┤
┆                └── ◎ test (mac)  7s ───┘
┆
└─ ◎ test (linux)  9s ••
   └─ ◎ cargo test

boxes
┆  ┌─────────────┐                                ┌──────────┐
┆  │ ● lint  8s  ├─────────────────────────────┬──┤ ○ deploy │
┆  └─────────────┘                             │  └──────────┘
┆  ┌─────────────┐     ┌────────────────────┐  │
┆  │ ● build 11s ├──┬──┤ ◎ test (linux)  9s ├──┤
┆  └─────────────┘  │  └────────────────────┘  │
┆                   │  ┌────────────────────┐  │
┆                   └──┤ ◎ test (mac)  7s   ├──┘
┆                      └────────────────────┘
```

Jobs in one stage can run side by side; each stage waits for an earlier one,
and jobs that haven't started yet show up as queued. In `columns` every
dependency is a line; one that skips a stage runs straight through it
(`lint` into `deploy` above). `columns` needs a wide terminal and falls back
to `stages` when it doesn't fit. `boxes` draws a pure graph: every job is a box holding its own steps, log tail
and annotations (cut to the box, which widens when there is room), with nothing
listed below; it falls back to `columns` when it doesn't fit. Without a
graph every layout shows the plain list.

On a terminal every frame fits the window, read afresh for each frame, so
resizing while watching just redraws at the new size. A layout too tall falls back
like one too wide (`boxes` to `columns` to `stages`), and what still doesn't
fit is cut from the middle with a dim `… 12 more lines`, keeping the header,
the graph and the status line in view.

When stdin is a terminal, `watch` and `dash` read keys and show them on a
hint line (`q quit · r refresh · l logs · e expand · g layout`, keys
bright, labels dim): `q` or `Esc` quits with exit `130`, like `Ctrl-C`; `r`
refreshes now; `g` switches to the next layout while watching a single run.
While watching a single run, `l`
shows or hides the log tail of running and failed jobs: it starts shown with
`--logs N`, otherwise hidden at 1 line, and hidden logs are not fetched. `e`
switches the tail between that size and 10 lines (showing it if hidden); the
last 10 lines are always kept, so expanding shows them at once.

## Try it without CI

`just demo` plays a scripted run against a built-in fake GitHub API — no
network, no token. Five jobs progress over ~30 seconds, with three finished
runs as history for the board and the ETA:

```
just demo                  # watch the live run to success (exit 0)
just demo --fail           # a test job fails, deploy is skipped (exit 1)
just demo watch --logs     # …with tailed job logs
just demo dash             # the live board
just demo run 40           # a finished failed run, with annotations
just demo serve            # keep the fake API up on :8787 for your own commands
just demo --theme nyan     # any built-in theme (see `doneyet themes`)
just demo-themes           # every theme on the failed run and the runs table
```

`just demo serve` prints ready-to-paste commands (`--api-base
http://127.0.0.1:8787 --token demo`); `doneyet rerun 42` restarts the scripted
run. Without `just`: `cargo run -p doneyet-cli --example demo -- [args]`.

## Providers

Where runs come from is worked out from what you point doneyet at:

| target                                   | provider |
|------------------------------------------|----------|
| a directory where act is running         | `act`    |
| an `act --json` file, or `-` for stdin   | `act`    |
| `OWNER/NAME`, a github.com URL           | `github` |
| a directory whose `origin` is on GitHub  | `github` |

No target means the current directory. Providers are tried in the order
`doneyet providers` lists them, skipping any that can't do what the command
needs, so a running act takes over `watch`, `runs` and `dash` in its project,
while `rerun` and `cancel` still go to GitHub. `--provider NAME` (or
`DONEYET_PROVIDER`, or `provider = "…"` in the config) skips detection.
Flags a provider doesn't support are refused with an error, e.g.
`--commit isn't available for act runs`.

## Local runs with act

Running your workflows locally with [act](https://nektosact.com)? `doneyet
watch` in the project taps into the act run going on there and watches it like
a GitHub run, from any terminal. Quitting doneyet never touches act.

```
act --json > .act.jsonl        # terminal 1: run act as usual, output to a file
doneyet watch --logs           # terminal 2: the full live view
```

Started before act? `doneyet watch --provider act` waits for it.

How much doneyet sees depends on how act was started:

- **`act --json` writing to a file** (any path): doneyet finds the file
  through the act process and follows it, so you get the same tree, step
  names, `--logs`, annotations from `::error` / `::warning`, and exact results
  as for a GitHub run.
- **plain `act`**: doneyet falls back to a coarse view from Docker. It shows
  jobs as their containers come and go, the running step's number and elapsed
  time, with no logs or step names. Results are inferred: a job whose container
  disappears passed, one whose container is still there when act exits failed.
  With act's `--rm` that can't be told apart, so jobs end as `neutral`.

Jobs come from `act -l` with the same arguments act was started with, so jobs
act skips after a failure show as skipped instead of vanishing. Exit codes,
themes, `--record`, `--format json`, `--timeout` and hooks work as for
`watch`. `doneyet watch ../other` watches another project; `doneyet watch
run.jsonl` (or `-` for stdin) reads a saved or piped `act --json` stream
instead, and `just demo-act` replays a recorded failing run without Docker. Pull requests, reruns, run links and the
history-based ETA do not apply to local runs.

## Dashboard

`doneyet dash` live-updates the recent-runs table until you quit. It only
lists runs — no per-run job fetch — and exits `130`, or `2` when `--timeout`
expires.

```
doneyet dash acme/api --limit 20 --interval 5
doneyet dash acme/api --commit abc1234     # only runs for that commit
doneyet dash acme/api --json | jq '.page.runs[].phase'
```

`--json` skips the interactive table and writes one line per polled page, in
the same versioned record format as `watch --format json` (`ts` is epoch
milliseconds): `{"v":1,"kind":"page","ts":…,"page":{"total_count":…,"runs":[…]}}`.

## Webhook mode (instant refresh)

Polling gets you 2–5s updates; webhooks get you milliseconds. Point a GitHub
webhook at a local listener and `doneyet` refetches immediately (ETag makes
each refetch cheap):

```
doneyet watch acme/api --webhook 127.0.0.1:4567 --webhook-secret "$SECRET"
```

- The listener validates `X-Hub-Signature-256` (HMAC-SHA256, constant-time);
  unsigned or wrongly signed deliveries are rejected with 401
- `workflow_run` and `workflow_job` events trigger a refresh; `ping` is
  acknowledged but ignored
- Since GitHub must reach your machine, expose the port through a tunnel:

```
smee.io     # npx smee-client --url https://smee.io/XXXX --target localhost:4567/webhook
ngrok       # ngrok http 4567  (use the forwarded URL in the webhook settings)
tailscale   # funnel serve on port 4567 also works
```

## Theming & rendering customization

Rendering is pure data: a `Theme` (serde-serializable, per-field defaults)
drives glyphs, colors, bar characters/width, step connector, header separator,
and the no-duration marker. The `Renderer` port, engine, and provider layers
never see it — themes live entirely in the widget/renderer layer, so a future
TUI/GUI frontend can adopt the same theme format.

```
doneyet themes                          # list the built-ins
doneyet watch acme/api --theme ascii    # 7-bit output for CI logs / dumb terms
doneyet runs  acme/api --theme dracula
```

| Theme     | Look |
|-----------|------|
| `default` | dots (`● ○ ◉`) with `✖ ⊘ ◷` for failed/cancelled/timed out, `•·` bar, pulsing `◌◎◉` circle while running |
| `classic` | the original look: `✔ ✖ ◐` glyphs, `█░` block bar |
| `ascii`   | 7-bit only (`+ x > .`), `#` bar |
| `neon`    | bright bold colors, `━` bar, braille spinner |
| `mono`    | no color, bold/dim only, `■□` bar, `◐◓◑◒` spinner |
| `retro`   | green phosphor, ASCII glyphs, `▓░` bar, rotating `<^>v` spinner |
| `dracula` | Dracula truecolor palette, arc spinner |
| `nyan`    | soft pastel rainbow trail rippling across a starfield, twinkling stars |
| `matrix`  | green digital rain bar, katakana spinner; failures take the red pill, cancels the blue |

`--theme random` (or `theme = "random"` in the config) picks one of these per
invocation and names it on stderr.

Try any of them on the demo: `just demo --theme nyan`, or `just demo-themes`
for a side-by-side gallery.

Each built-in is its own module in `crates/doneyet-ux/src/theme/builtin/`,
registered in one list there. `--theme` also accepts a path to a JSON theme file, so a theme can set only
what it wants — everything else takes the `classic` theme's values:

```json
{ "bar": { "width": 5, "filled": "@", "empty": "-" },
  "glyphs": { "success": "✔", "failure": "✘" },
  "ink": { "success": { "color": "Green", "bold": true },
           "failure": { "color": { "Rgb": [255, 85, 85] } } },
  "tree": { "branch": "├", "last": "└", "dash": "─" },
  "spinner": "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏",
  "rainbow": ["Red", "Yellow", "Green", "Cyan", "Blue", "Magenta"] }
```

Jobs hang off the run as a tree, and each job's active steps, log tail and
annotations hang off the job; `tree` sets the elbows and `connector` the
vertical line. Colors are the 8 ANSI names, their `Bright*` variants, or `{"Rgb": [r, g, b]}`.
`spinner` frames replace the in-progress glyph and advance one frame per
redraw (each poll, so `--interval 1` animates fastest); `rainbow` paints each
filled bar cell in turn and ripples the colors every redraw.

Save it anywhere and pass the path: `--theme ~/.config/doneyet/gruvbox.json`.

## Configuration

Defaults can live in a TOML file instead of repeated flags. The path is
`$DONEYET_CONFIG`, or `~/.config/doneyet/config.toml` when that is unset.
Precedence is command line > config file > built-in default.

```toml
interval = 3        # poll interval (watch and dash), seconds
theme = "ascii"     # built-in theme name or path to a JSON theme file
notify = true       # fire notify-send when a watched run finishes
api_base = "https://github.example/api/v3"   # GitHub API base URL
provider = "github"  # skip detection (see `doneyet providers`)
layout = "columns"  # how jobs are arranged (see `doneyet layouts`)
```

A missing file is fine; a file that fails to parse is a hard error (exit 4).

```
doneyet config path          # print the effective config path
doneyet config init          # write a starter file (refuses to overwrite)
doneyet config init --force  # overwrite an existing file
```

## Shell completions

```
doneyet completions zsh > _doneyet    # print the script (bash, zsh, fish, elvish, powershell)
doneyet completions zsh --install     # write it and print how to enable it
```

`--install` writes into `$DONEYET_COMPLETIONS_DIR`, else
`$XDG_DATA_HOME/doneyet/completions`, else
`~/.local/share/doneyet/completions`, then prints the line to add to your
shell's startup file.

## Recording

`--record` taps the render stream: every frame and the final outcome are
mirrored to a JSONL file while the terminal keeps rendering normally. It's a
decorator on the `Renderer` port, so the engine can't tell the difference —
and a future TUI gets recording for free by wrapping the same way.

```
doneyet watch acme/api --record run.jsonl
```

Schema (versioned, one record per line):

```json
{"v":1,"kind":"render","world":{...},"events":[...]}
{"v":1,"kind":"finish","outcome":{...}}
```

Records are full domain snapshots (`World`, `DomainEvent`, `Outcome`), each
stamped with a wall-clock `ts`. If the recording file becomes unwritable
mid-run, recording is disabled with a warning; the watch keeps going.

Replay a recording offline — no API access, any theme, exit code preserved:

```
doneyet replay run.jsonl               # instant dump
doneyet replay run.jsonl --realtime    # at the recorded wall-clock pace
```

## Scripting

`watch --format json` writes the same versioned records straight to stdout,
one per line, with no terminal decoration — pipe it into `jq` or another tool:

```
doneyet watch acme/api --format json | jq 'select(.kind == "finish") | .outcome'
```

The exit code is still the run's conclusion, so the command stays
script-friendly. `--format json` only applies to run watching (`--run-id` or
the latest run) and cannot be combined with `--record`.

Hooks run a shell command (`sh -c`) once a watch finishes, after the terminal
is restored. Pass-like conclusions (success, skipped, neutral) pick
`--on-success`; everything else picks `--on-failure`. A failing hook is
reported on stderr and does not change the exit code. A watch that hits
`--timeout` or is interrupted runs no hook.

```
doneyet watch acme/api --on-success 'notify-send shipped' --on-failure 'notify-send "CI failed"'
```

## Status

Milestone 6 complete — all planned MVP milestones shipped:

- `doneyet watch [TARGET] [-b branch] [--commit SHA] [--pr N] [--run-id N] [--interval N] [--timeout N] [--format term|json] [--on-success CMD] [--on-failure CMD]` —
  live inline redraw of the latest run; exits with the run's conclusion.
  With `--commit SHA` every workflow run for that commit is followed as a
  live table; `--pr N` resolves the PR head SHA and does the same. The exit
  code is the worst conclusion (failure beats cancelled/timeout beats success).
  While a run is in progress the status line shows an ETA
  (`3m12s (~1m28s left)`) derived from the median duration of recent
  runs of the same workflow. Running and queued jobs show how long they
  took last time (`last 2m01s`, from the newest finished run where that job
  succeeded), and a running job's bar fills toward that time. `--logs` tails the last N lines of
  in-progress and failed jobs as a rolling tail that follows new output
  (default 1 line); a log fetch failure does not
  stop the watch. GitHub doesn't stream a running job's log (its API answers
  404, or a copy minutes old that doesn't grow), so a running GitHub job
  shows a gray `logs when the job finishes` until then; act streams logs as they are written. `--grep PATTERN` filters tailed lines to those
  containing the substring. `--job NAME` shows only jobs whose name
  contains NAME (case-sensitive substring); watch only. `--notify` fires
  a desktop notification (`notify-send`) when the run finishes
- transient network/transport errors and 5xx API failures are retried with
  backoff; rate limits (429, and GitHub's 403 primary and secondary limits)
  wait for `retry-after`, at least one poll interval and at most 60s.
  `watch` (and `dash`/`--commit` modes) survives them instead of aborting
- `doneyet dash [TARGET] [-b branch] [--event E] [--commit SHA] [--limit N] [--interval N] [--timeout N] [--json]` —
  live recent-runs table until quit (`q` / `Esc` / `Ctrl-C`, exit `130`)
- `doneyet runs [TARGET] [-b branch] [--event E] [--limit N]` — colorful recent-runs table
- `doneyet run <ID> [--repo TARGET]` — static single-run view + exit code
- `doneyet rerun <ID> [--failed-only] [--repo TARGET]` — queue a rerun of the
  whole run, or only its failed jobs with `--failed-only`
- `doneyet cancel <ID> [--repo TARGET]` — cancel an in-progress run
- `doneyet config path|init [--force]` — show or create the config file
- `doneyet completions <SHELL> [--install]` — shell completion scripts
- `doneyet themes` — list the built-in themes for `--theme`
- `doneyet providers` — list the run providers, in detection order
- `doneyet layouts` — list the job layouts for `--layout`, in `g` order
- `--provider NAME` on any command — pick the provider instead of detecting it
- bare `doneyet TARGET` is shorthand for `watch` (a target with a `/`, an
  existing path, or `-`)
- the target defaults to the current directory (its `origin` remote and
  checked-out branch); GitHub token from `--token` /
  `DONEYET_TOKEN` / `GH_TOKEN` / `GITHUB_TOKEN` / `gh auth token`
- `--api-base` for GitHub Enterprise, `--no-color`, `--width`, `--layout`
- color follows the usual environment conventions: off with `NO_COLOR`
  (any non-empty value), `TERM=dumb` or `CLICOLOR=0`, or when stdout isn't a
  terminal; `CLICOLOR_FORCE=1` turns it on anyway, except under `NO_COLOR`
- exit codes: `0` pass · `1` fail · `2` cancelled/timeout · `130` ctrl-c · `4` error

Engine: ETag-polling watch loop with push-source preemption and cancellation,
paused-clock tested; renderer goldens; provider contract suite on wiremock;
webhook push source with HMAC validation (unit + end-to-end tested).

Roadmap: TUI/GUI frontends on the same `Renderer` port, more CI providers on
the `RunSource` capability traits — `doneyet-contract`'s neutral suite holds every
provider (GitHub and act today) to the same invariants.
The live runs board is `doneyet dash`.

## Architecture

Hexagonal (ports & adapters):

| Crate              | Role                                                      |
|--------------------|-----------------------------------------------------------|
| `doneyet-core`     | domain model, diff engine, job graph, ports (`RunSource`/`LogSource`/`AnnotationSource`/`GraphSource`, `PipelineProvider`, `Renderer`, `PushSource`) — no I/O |
| `doneyet-github`   | provider (`crates/providers/github`): GitHub Actions REST adapter (ETag polling) |
| `doneyet-act`      | provider (`crates/providers/act`): taps a running local act: follows its `--json` output, or watches its Docker containers |
| `doneyet-workflow` | reads GitHub Actions workflow files into a job graph (`needs:`), for GitHub and act |
| `doneyet-ux`       | rendering layer: glyphs, themes, job layouts, frames, runs table, JSONL recording |
| `doneyet-app`      | watch engine (poll/push loop, exit codes)                 |
| `doneyet-contract` | provider conformance test suite (dev-only, provider-agnostic) |
| `doneyet-cli`      | binary `doneyet`, composition root                        |

Adding a provider (CircleCI, GitLab, …), a renderer, a job layout or a theme:
[docs/extending.md](docs/extending.md) describes each interface and what the
engine expects from it.

## Development

```
nix develop   # or: direnv allow — the whole toolchain, and installs the git hooks
just check    # the gate (below); CI runs exactly this as `just ci`
just fmt      # format Rust, TOML (taplo) and Nix (nixpkgs-fmt)
just test     # nextest only, no coverage
just oldest-rust # build on the oldest supported Rust (rust-version in Cargo.toml)
just ci-linux # the gate in a Linux container, as CI's non-root runner (needs docker)
```

`just check` runs `fmt-check` (rustfmt, taplo, nixpkgs-fmt), `clippy -D
warnings`, `coverage` (the tests, failing if line coverage drops below
`coverage_floor` in the justfile: 100%, so every new line needs a test), `doc` (rustdoc with warnings as errors), `deny`,
`typos`, `shear` (unused dependencies) and `commits` (every commit since the
last release follows [Conventional Commits](https://www.conventionalcommits.org);
merge commits are ignored, and Dependabot writes `chore(deps): …` / `ci(deps): …`).
Outside `nix develop`, steps whose tool is missing are skipped with a note;
in CI (`CI` set) they fail instead. Lints shared by every crate live in
`[workspace.lints]` in `Cargo.toml`.

Git hooks come from `lefthook.yml` (`just hooks` installs them by hand):

- **pre-commit**, on staged files: rustfmt, taplo, nixpkgs-fmt, typos,
  whitespace errors and conflict markers, and gitleaks for secrets
- **commit-msg**: the message must be a Conventional Commit (`cog verify`)
- **pre-push**: `just check`

Releases are automated with [release-please](https://github.com/googleapis/release-please):
it keeps a release pull request open with the next version and `CHANGELOG.md`,
worked out from the commit messages. Merging it tags the release, creates a
draft GitHub release, and runs `just release-build TAG`, which starts the dist
workflow that builds the binaries, attaches them and publishes the release.
This uses the workflow's own token, so the repository needs **Settings →
Actions → General → Allow GitHub Actions to create and approve pull
requests** turned on. `just release-build vX.Y.Z` also works by hand (with
`gh` logged in) to rebuild a release.

Dependabot keeps cargo deps and GitHub Actions fresh. Agent/contributor
conventions live in [AGENTS.md](AGENTS.md).
