#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p conformance/out
docker build -q -t peersim-oracle oracle >/dev/null
docker build -q -t peersim-fuzz conformance/fuzz >/dev/null
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/work" -w /work \
    -e HOME=/tmp -e CARGO_HOME=/work/.cargo-home -e CARGO_TARGET_DIR=/work/target/conformance \
    peersim-fuzz bash -ec '
        cargo build --release --locked --workspace
        cargo test --release --locked --workspace --quiet >conformance/out/tests.log || { cat conformance/out/tests.log; exit 1; }
        bash conformance/tests/checkconfig.sh
        cargo test --release --locked -p psconfig --test jep_diagnostics -- --ignored
        bash conformance/tests/stock-components.sh
        bash conformance/tests/file-output.sh 2>conformance/out/file-output.log
        bash conformance/tests/inet.sh
        bash conformance/tests/commands.sh
        bash conformance/tests/churn.sh
    '
conformance/tests/selftest.sh >conformance/out/selftest.log 2>&1 || { cat conformance/out/selftest.log; exit 1; }
conformance/run.sh --image peersim-fuzz --failed --refresh-oracle "$@"
