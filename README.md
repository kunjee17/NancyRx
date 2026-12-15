# NancyRx

A NancyFX-inspired web framework for Rust. This first slice serves a hello-world
endpoint using Tower, Hyper, and Tokio.

## Run

Install stable Rust, then start the server:

```sh
cargo run --locked
```

In another terminal:

```sh
curl -i http://127.0.0.1:3000/
```

`GET /` returns `200 OK` with `Hello, world!` as plain text. Unknown paths return
`404 Not Found`; other methods on `/` return `405 Method Not Allowed`.
Stop the server with Ctrl+C.

## Check

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets --all-features
```

GitHub Actions runs these checks on every push and pull request, and can also be
started manually. Commit `Cargo.lock` to keep local and CI dependency resolution
consistent.

CI also generates test coverage and rejects functions with a CRAP (Change Risk
Anti-Patterns) score above 30. Run the same check locally:

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --version 0.8.7 --locked
cargo install cargo-crap --version 0.2.2 --locked
cargo llvm-cov --locked --all-targets --all-features --lcov --output-path target/lcov.info
cargo crap --lcov target/lcov.info --exclude 'tests/**' --threshold 30 --fail-above
```

The CRAP check analyzes production code, including the server entry point, using
measured line coverage. Test files are excluded; functions without coverage are
scored pessimistically.

The handler lives in `src/lib.rs`; `src/main.rs` adapts its Tower service to Hyper
and accepts connections on `127.0.0.1:3000`. Integration tests exercise the handler
through Tower without opening a network port.
