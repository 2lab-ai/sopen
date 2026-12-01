# sopen task runner (llmux conventions)

# Format + lint + test — the gate before every commit. The plain commands cover the app
# (`default-members`); `cargo fmt` the whole workspace; the `-p` lines the `sopen B` crates
# (`.github/workflows/clients.yml` runs the same for them).
check:
    cargo fmt --check
    cargo clippy --all-targets --locked -- -D warnings
    cargo clippy -p origin-proto -p sopen-remote --all-targets --locked -- -D warnings
    cargo test --locked
    cargo test --locked -p origin-proto -p sopen-remote

# Run tests
test:
    cargo test --locked
    cargo test --locked -p origin-proto -p sopen-remote

# Build release binary
build:
    cargo build --release --locked

# Format the tree
fmt:
    cargo fmt
