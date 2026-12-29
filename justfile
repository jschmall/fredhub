# The checks before a change is ready. Rust, Node 20 or later and Python 3 must be on this computer.

# List the commands
default:
    @just --list

# Run every check; stop at the first one that fails
check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --release --workspace
    scripts/js-test.sh
    scripts/check-changelog.py
    scripts/test_data_pack.py
    scripts/test_fcc_sites.py
