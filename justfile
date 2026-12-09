# Local parity with CI. Install: cargo install just
set dotenv-load := false

default: ci

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

lint:
    cargo clippy --all-targets --all-features --locked -- -D warnings

# The CPU-heavy suites (slow_chain_tests, soak_invariants_tests,
# soak_network_tests) are part of the standard gate: they are the only
# coverage for full retarget walks, history-window growth, lock-expiry
# walks, and multi-node fork soaks, so a green `test` that skips them
# would let consensus regressions through. They run with limited test
# threads to bound peak memory in constrained CI containers.
test:
    cargo test --lib --bins --locked
    cargo test --doc --locked
    cargo test --locked --test chain_tests --test dao_tests --test dev_fee_tests \
        --test emission_harness_tests --test era_nine_boundary_tests \
        --test integration_tests --test p2p_tests --test reorg_persistence_tests \
        --test treasury_tests --test wire_format_tests
    cargo test --locked --test slow_chain_tests -- --test-threads=2
    cargo test --locked --test soak_invariants_tests -- --test-threads=2
    cargo test --locked --test soak_network_tests -- --test-threads=2

test-slow:
    cargo test --locked --test slow_chain_tests -- --test-threads=2
    cargo test --locked --test soak_invariants_tests -- --test-threads=2
    cargo test --locked --test soak_network_tests -- --test-threads=2

soak-full:
    SLASH_SOAK_OPS=100000 SLASH_NETWORK_SOAK_OPS=600 SLASH_NETWORK_SOAK_FORK=8 cargo test --locked --test soak_invariants_tests -- --test-threads=2
    SLASH_NETWORK_SOAK_OPS=600 SLASH_NETWORK_SOAK_FORK=8 cargo test --locked --test soak_network_tests -- --test-threads=2

docs:
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features --locked --open

audit:
    cargo audit
    cargo deny check

bench-smoke:
    cargo bench --no-run --locked

ci: fmt-check lint test docs

# Local parity with the release workflow's aarch64 leg. Requires the
# cross gcc (Debian/Ubuntu: gcc-aarch64-linux-gnu).
build-aarch64:
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
        cargo build --release --locked --target aarch64-unknown-linux-gnu
