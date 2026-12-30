#!/usr/bin/env bash
# Explore every scenario of crates/zxmr-core/tests/reserve_model.rs, or only
# those named: check.sh [scenario...]. Fails if a property breaks.
set -euo pipefail
cd "$(dirname "$0")/../../.."
# A release build for speed, with the code's own debug assertions; apart from
# target/release, so that it does not rebuild what others build there.
export CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-target}/reserve-model
exec cargo test -p zxmr-core --release --locked --test reserve_model -- --ignored --nocapture "$@"
