default:
    @just --list

coverage_floor := "100"
rust_version := `sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml`

# format Rust, TOML and Nix files
fmt:
    cargo fmt --all
    @just _tool taplo taplo fmt
    @just _tool nixpkgs-fmt nixpkgs-fmt flake.nix

# check formatting without changing files
fmt-check:
    cargo fmt --all --check
    @just _tool taplo taplo fmt --check
    @just _tool nixpkgs-fmt nixpkgs-fmt --check flake.nix

clippy:
    cargo clippy --workspace --all-targets --locked -- -D warnings

lint: fmt-check clippy

fix:
    cargo clippy --workspace --all-targets --fix --allow-dirty -- -D warnings
    just fmt

test *args:
    cargo nextest run --workspace --locked {{args}}

# the tests, with line coverage; fails below coverage_floor
coverage:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v cargo-llvm-cov >/dev/null 2>&1; then
        cargo llvm-cov nextest --workspace --locked --fail-under-lines {{coverage_floor}}
    elif [ -n "${CI:-}" ]; then
        echo "cargo-llvm-cov is required in CI" >&2
        exit 1
    else
        echo "cargo-llvm-cov not installed; running the tests without coverage (nix develop provides it)"
        cargo nextest run --workspace --locked
    fi

doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked

deny:
    cargo deny check

typos:
    @just _tool typos typos

# dependencies no crate uses
shear:
    @just _tool cargo-shear cargo shear

# every commit since the last release follows Conventional Commits
commits:
    @just _tool cog cog check --from-latest-tag

# build with the oldest supported Rust (rust-version in Cargo.toml)
oldest-rust:
    rustup toolchain install {{rust_version}} --profile minimal --no-self-update
    cargo +{{rust_version}} check --workspace --all-targets --locked

# the gate: everything CI runs except oldest-rust
check: lint coverage doc deny typos shear commits

ci: check

# run `just ci` in a Linux container like the CI runner (non-root, nix): just ci-linux [linux/amd64]
ci-linux platform="":
    #!/usr/bin/env bash
    set -euo pipefail
    command -v docker >/dev/null 2>&1 || { echo "ci-linux needs docker" >&2; exit 1; }
    platform="{{platform}}"
    suffix="${platform//\//-}"
    docker run --rm ${platform:+--platform "$platform"} -e CI=true \
        -v "doneyet-nix${suffix:+-$suffix}:/nix" \
        -v "doneyet-linux-target${suffix:+-$suffix}:/work/target" \
        -v "$PWD:/src:ro" nixos/nix sh -c '
    set -e
    nix="nix --extra-experimental-features nix-command --extra-experimental-features flakes"
    git config --global --add safe.directory "*"
    cd /src && tar --exclude=./target -cf - . | (cd /work && tar xf -)
    mkdir -p /home/runner && chown -R 1000:1000 /work /home/runner
    cd /work
    $nix print-dev-env > /tmp/env.sh
    $nix shell nixpkgs#util-linux nixpkgs#bash -c setpriv --reuid=1000 --regid=1000 --clear-groups \
        env HOME=/home/runner GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0="*" \
        bash -c ". /tmp/env.sh; cd /work; just ci"
    '

# build and publish the binaries for a release tag (release-please does this after a release)
release-build tag:
    gh workflow run release.yml --field tag={{tag}}

# install the git hooks from lefthook.yml (nix develop does this for you)
hooks:
    lefthook install

snapshots:
    UPDATE_SNAPSHOTS=1 cargo nextest run -p doneyet-ux

[private]
_tool tool +command:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v {{tool}} >/dev/null 2>&1; then
        {{command}}
    elif [ -n "${CI:-}" ]; then
        echo "{{tool}} is required in CI" >&2
        exit 1
    else
        echo "{{tool}} not installed; skipping (nix develop provides it)"
    fi

watch repo="acme/api" *args:
    cargo run -q -p doneyet-cli -- watch {{repo}} {{args}} || { code=$?; [ "$code" -eq 130 ] || exit "$code"; }

runs repo="acme/api" *args:
    cargo run -q -p doneyet-cli -- runs {{repo}} {{args}}

dash repo="acme/api" *args:
    cargo run -q -p doneyet-cli -- dash {{repo}} {{args}} || { code=$?; [ "$code" -eq 130 ] || exit "$code"; }

# simulated run against a fake GitHub API: just demo [--fail] [dash|runs|run 40|serve|watch --logs]
demo *args:
    cargo run -q -p doneyet-cli --example demo -- {{args}} || { code=$?; [ "$code" -eq 130 ] || exit "$code"; }

# a recorded act run, replayed at a watchable pace (no Docker): just demo-act [fail|pass] [--theme nyan]
demo-act kind="fail" *args:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -q -p doneyet-cli
    while IFS= read -r line; do printf '%s\n' "$line"; sleep 0.15; done \
        < crates/providers/act/fixtures/{{kind}}.jsonl \
        | ./target/debug/doneyet watch - {{args}} || { code=$?; [ "$code" -eq 130 ] || exit "$code"; }

# every built-in theme on the demo's failed run and runs table: just demo-themes [--no-color]
demo-themes *args:
    #!/usr/bin/env bash
    set -euo pipefail
    for theme in $(cargo run -q -p doneyet-cli -- themes); do
        printf '\n── %s ──\n' "$theme"
        cargo run -q -p doneyet-cli --example demo -- run 40 --theme "$theme" {{args}} || true
        cargo run -q -p doneyet-cli --example demo -- runs --theme "$theme" {{args}}
    done
