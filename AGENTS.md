# doneyet — agent guide (read first)

**What:** realtime CI/CD pipeline watcher CLI in Rust. GitHub Actions and
local act runs today; the ports are built for more providers and more
frontends later.

**Repo:** cargo workspace, eight crates, zero
external services needed for tests (wiremock everywhere).

## Session rules

1. **The gate is `just check`** = formatting (rustfmt, taplo, nixpkgs-fmt) +
   `clippy -D warnings` + nextest under cargo-llvm-cov (fails below
   `coverage_floor` in the justfile, which is 100: every new line and closure
   needs a test; never lower it, and never hide code from coverage with
   `#[coverage(off)]`, ignore patterns or cfg tricks; restructure truly
   unreachable branches away instead) + rustdoc `-D warnings` + `cargo deny` +
   typos + cargo-shear + Conventional Commits since the last tag. CI runs the
   same recipes (`just ci`, `just oldest-rust`) and nothing else; put new CI steps in
   the justfile, not in workflow YAML. The local machine is the referee;
   nothing is done until this is green.
2. **TDD is mandatory.** Write the failing test first; derive expectations
   from ports, GitHub REST/webhook docs, or fixture shapes — never mirror the
   implementation. Renderer goldens are regenerated with
   `UPDATE_SNAPSHOTS=1 cargo nextest run -p doneyet-ux`, never hand-edited.
3. **Architecture is law:**
   - `doneyet-core` has **no I/O deps** (no tokio, no reqwest, no
     serde_json; serde + jiff + async-trait are fine)
   - providers implement the capability traits (`RunSource`,
     `LogSource`, `AnnotationSource`, `GraphSource`; `PipelineProvider` is
     the blanket aggregate) and every new provider must pass
     `doneyet-contract`
   - renderers implement `Renderer`; decorate, don't branch (see
     `TeeRenderer`) — the engine must not know what it is talking to
   - naming avoids "CI" prefixes: workflows are CD too; "pipeline" and
     "run" are the neutral vocabulary
4. **Dependency direction:** `cli → app / ux / github / act → core`
   (`github / act → workflow → core` for workflow files), never the
   reverse. New deps go in the root `[workspace.dependencies]` and, if a new
   license appears, `deny.toml`'s allowlist — `cargo deny check` will tell you.
5. **Failure semantics are contracts** (rustdoc on `ProviderError` in
   `ports.rs`): a dead `PushSource` degrades to polling (never kills a watch),
   renderer failure is fatal, transport errors are retried, rate limits back
   off (push hints never cut a backoff short), and auth or other
   non-retryable provider errors abort with exit 4.
6. **Exit codes are public API:** 0 pass, 1 fail, 2 cancelled/timed-out,
   130 ctrl-c, 4 error.
7. **Commits** follow Conventional Commits (`feat(cli): …`, `fix(ux): …`);
   the commit-msg hook and `just commits` enforce it, and release-please
   derives versions and the changelog from them. Never hand-edit
   `CHANGELOG.md` or the version in `Cargo.toml`.
8. **Style:** no code comments unless asked (the exception: rustdoc on the
   extension interfaces — ports, `ProviderAdapter`, `Theme`, `JobLayout` — kept in step
   with `docs/extending.md`); match the existing voice;
   rustfmt defaults are canonical (no rustfmt.toml on purpose).

## Dev loop

```
nix develop          # or: direnv allow
just check
just ci-linux        # same gate in a Linux container (CI is Linux); run it
                     # after touching OS-, terminal- or environment-facing code
cargo run -p doneyet-cli -- runs acme/api --api-base http://…
just demo            # scripted run on a fake GitHub API; no network/token
```

Tokens for manual runs: `--token`, `DONEYET_TOKEN`, `GH_TOKEN`,
`GITHUB_TOKEN`, or `gh auth token`. `--api-base` points the provider at any
GitHub-shaped API (wiremock in tests, GHES in prod).

## Fast pointers

- Extension guide (providers, adapters, renderers, themes): `docs/extending.md`
- Ports (all traits): `crates/doneyet-core/src/ports.rs`
- Providers: one crate each under `crates/providers/<name>/` (`github`, `act`;
  crate names `doneyet-<name>`); new providers go there too
- Provider conformance suite: `crates/doneyet-contract` (+ fixtures in
  `crates/doneyet-contract/fixtures/`); `suite` is GitHub/HTTP-shaped,
  `neutral` is what every provider must pass
- Provider adapters (target detection, `--provider`, per-provider feature
  checks): `crates/doneyet-cli/src/provider/`; add a module implementing
  `ProviderAdapter` and list it in `ALL`. Commands never name a provider
- Local act tap-in: `crates/providers/act`. It never runs act itself; it finds
  a running act (`host::Host`; `SystemHost` only runs commands through the
  `host::System` seam, so the logic is tested with canned outputs) and follows
  its `--json` file or polls its Docker containers. Recorded real `act --json` streams live in
  `crates/providers/act/fixtures/`; re-record from a scratch repo, never
  hand-edit
- Watch engine (poll/push/cancel loop): `crates/doneyet-app/src/engine.rs`
- Rendering, themes, goldens, recording: `crates/doneyet-ux`
  (snapshots in `crates/doneyet-ux/tests/snapshots/`)
- Built-in themes: one adapter module per theme in
  `crates/doneyet-ux/src/theme/builtin/<name>.rs` exporting `BUILTIN`; add it
  to `ALL` in `builtin/mod.rs` (names, `doneyet themes`, `random` and goldens
  follow from that list)
- CLI composition root (flags, command wiring): `crates/doneyet-cli/src/lib.rs`;
  target parsing, provider detection and repo/branch defaults:
  `crates/doneyet-cli/src/provider/` (git helpers in `repo.rs`)
- Job graph (`needs:`): model and stage grouping in
  `crates/doneyet-core/src/graph.rs`; workflow-file parsing in
  `crates/doneyet-workflow` (used by GitHub and act)
- Job layouts (`stages`, `columns`, `boxes`): one module per layout in
  `crates/doneyet-ux/src/layout/builtin/<name>.rs` exporting `BUILTIN`; add it
  to `ALL` in `builtin/mod.rs` (`--layout`, `g`, `doneyet layouts` follow);
  `columns` and `boxes` share routing and sizing in `builtin/graph.rs`
- Keys and the hint line (`q`/`r`/`l`/`e`/`g`, raw mode): `crates/doneyet-cli/src/keys.rs`
- Tooling: `justfile` (every gate step; CI only calls recipes), `lefthook.yml`
  (git hooks), `cog.toml`, `.taplo.toml`, `release-please-config.json` +
  `.release-please-manifest.json`. `.github/workflows/release.yml` is
  generated by dist from `dist-workspace.toml`: change the config and run
  `dist generate` with the pinned `cargo-dist-version`, never hand-edit it
- Manual-testing fake GitHub (scripted run, `just demo`):
  `crates/doneyet-cli/examples/demo.rs`
- User-facing behavior: `README.md` (usage, config, completions, hooks,
  theming, recording, webhooks)
