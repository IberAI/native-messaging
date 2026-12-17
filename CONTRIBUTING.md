# Contributing

This is a library used by native hosts, including Proton Pass Desktop. Keep the
`0.3` public API compatible when changing dependencies or tests. A `Cargo.toml`
version requirement is a compatible range, not an exact pin; applications choose
their own resolved versions and lockfiles.

## Local checks

Use the stable Rust toolchain with `rustfmt` and `clippy` installed. Install
`cargo-audit` and `actionlint` separately for the last two checks:

```sh
rustup component add rustfmt clippy
cargo fmt --all -- --check
cargo test --all-targets --no-fail-fast
cargo test --all-features --all-targets --no-fail-fast
cargo test --no-default-features --all-targets --no-fail-fast
cargo test --no-default-features --features install --all-targets --no-fail-fast
cargo test --doc --all-features
cargo test --doc --no-default-features
cargo clippy --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --no-default-features
cargo check --release --all-features
cargo package
cargo audit
actionlint
```

The coverage workflow also requires `llvm-tools-preview` and `cargo-llvm-cov`.
To generate both reports from one test run locally:

```sh
cargo llvm-cov --all-features --workspace --all-targets --lcov --output-path lcov.info
cargo llvm-cov report --html
```

When reviewing uncommitted changes, use `cargo package --allow-dirty` to
verify the package. CI runs `cargo package` on a clean checkout.

`cargo audit` checks the resolved `Cargo.lock` against RustSec. The lockfile is
ignored for this library and is generated locally by Cargo; the weekly
dependency-audit workflow generates a fresh lockfile before scanning.

To run the process simulation locally, install Python 3 and run:

```sh
cargo build --examples --all-features
python tests/simulate_stdio.py target/debug/examples
```

Run the Windows registry job when changing registry behavior. CI runs default,
all, no-default, and install-only feature configurations on Linux, macOS, and
Windows. The simulated browser test runs in each matrix
entry and needs loopback networking; it does not contact external services.
The process simulation runs in the default and all-features jobs.

The manifest tests redirect user data directories into temporary paths. Keep
new installation tests at `Scope::User` and use `tests/common::sandbox_env` so
tests never write to a real browser installation. Environment-changing tests
should use `#[serial]` within their integration test binary.

## Documentation

Add a runnable Rustdoc example for public APIs where possible. `cargo test
--doc` executes Rustdoc examples; blocks marked `ignore` are skipped. Use
`no_run` only when a snippet compiles but must not execute during tests, such
as an example that reads the process's real stdin or installs manifests.

## Dependency updates

Check the current stable release and MSRV of each direct dependency. Prefer
compatible version requirements and keep optional dependencies behind their
existing features. Then run the full CI matrix before publishing. This library
does not commit a `Cargo.lock`, so each consumer resolves dependencies in its
own lockfile. A dependency floor update may raise the minimum Rust version;
review that impact before release.

## Releases

Published crate versions cannot be overwritten. Before pushing a new release
tag, increment `Cargo.toml`'s version and use the matching `v` tag. The release
workflow checks that they match, runs the platform preflight, publishes to
crates.io, and then creates the GitHub Release.
