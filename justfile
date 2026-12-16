check_jobs := env("NANCY_CHECK_JOBS", "1")
export CARGO_BUILD_JOBS := check_jobs
export RUST_TEST_THREADS := check_jobs

default:
    @just --list

# Build all targets with one compiler worker.
build features="--all-features":
    cargo build --locked --all-targets {{features}}

# Run unit and integration tests serially with nextest.
test features="--all-features":
    cargo nextest run --locked --all-targets {{features}} --build-jobs {{check_jobs}} --test-threads {{check_jobs}} --status-level fail --final-status-level fail

# Run one integration-test binary, e.g. just test-one custom_binding.
test-one target features="--all-features":
    cargo nextest run --locked --test {{target}} {{features}} --build-jobs {{check_jobs}} --test-threads {{check_jobs}} --status-level fail --final-status-level fail

# Nextest does not run doctests; keep them in a separate step.
docs features="--all-features":
    cargo test --locked --doc {{features}}

# Format the entire Cargo scope, including path dependency fixtures.
fmt:
    cargo fmt --all
    cargo fmt --manifest-path tests/fixtures/compiled-views/Cargo.toml
    cargo fmt --manifest-path tests/fixtures/invalid-compiled-view/Cargo.toml
    cargo fmt --manifest-path tests/fixtures/release-consumer/Cargo.toml --all
    cargo fmt --manifest-path fuzz/Cargo.toml

# Match the formatting check used by CI.
fmt-check:
    cargo fmt --all -- --check
    cargo fmt --manifest-path tests/fixtures/compiled-views/Cargo.toml -- --check
    cargo fmt --manifest-path tests/fixtures/invalid-compiled-view/Cargo.toml -- --check
    cargo fmt --manifest-path tests/fixtures/release-consumer/Cargo.toml --all -- --check
    cargo fmt --manifest-path fuzz/Cargo.toml -- --check

# Lint every target with warnings denied.
lint features="--all-features":
    cargo clippy --locked --all-targets {{features}} -- -D warnings

# Validate the Nancy 2 inventory and its validator tests.
parity:
    python3 scripts/parity.py
    python3 -m unittest discover -s tests -p test_parity.py

# Generate actual coverage with the existing production-code scope.
coverage:
    cargo llvm-cov nextest --locked --all-targets --all-features --lcov --no-default-ignore-filename-regex --ignore-filename-regex '/([.]cargo|[.]rustup|rustc|target|tests)/' --output-path target/lcov.info --build-jobs {{check_jobs}} --test-threads {{check_jobs}} --status-level fail --final-status-level fail

# Generate fresh coverage, then enforce the unchanged CRAP threshold.
crap: coverage
    cargo crap --lcov target/lcov.info --exclude 'tests/**' --threshold 30 --fail-above --jobs {{check_jobs}} --summary

# Save a full report without flooding the terminal (uses the latest coverage).
crap-report:
    cargo crap --lcov target/lcov.info --exclude 'tests/**' --threshold 30 --fail-above --jobs {{check_jobs}} --format markdown --output target/crap-report.md

# Run checks in order; no build/test commands overlap.
check features="--all-features": fmt-check parity (build features) (lint features) (test features) (docs features)

# Compile real Askama templates and run after removing their sources.
view-fixtures:
    python3 scripts/check-view-fixtures.py

# Full local verification: both feature configurations, then coverage and CRAP.
verify: (check "--all-features") (check "--no-default-features") view-fixtures host-smoke feature-check release-check crap

# Build and run the CLI without its source tree, including SIGTERM shutdown.
host-smoke:
    python3 scripts/check-host-deployment.py

# Exercise the actual container through a TLS Nginx proxy (requires Docker).
docker-smoke:
    python3 scripts/check-docker-deployment.py

# Exercise a bounded native sanitizer fuzz campaign.
fuzz-smoke:
    python3 scripts/check-fuzz.py

# Build actual package consumers and run without their source trees.
release-smoke:
    python3 scripts/check-release.py

# Audit supported/deferred scope and fresh package evidence.
release-audit:
    python3 scripts/release-audit.py
    python3 -m unittest discover -s tests -p test_release_policy.py

release-check: release-smoke release-audit

# Check each new optional adapter without enabling the other adapters.
feature-check:
    cargo check --locked --lib --no-default-features --features tracing
    cargo check --locked --lib --no-default-features --features testing
    cargo check --locked --lib --no-default-features --features diagnostics
