#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --locked
scripts/build-worker.sh --bins --example fixture
scripts/build-session.sh test
python3 -u tests/tunnel.py
