#!/usr/bin/env bash
# Builds the wheel, and tests it against the commands on the oldest and the newest Python version.
# The wheel is left in target/python/wheels.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target/python
docker run --rm -v "$PWD:/work" -w /work -e CARGO_HOME=/work/target/python/cargo-home \
    -e CARGO_TARGET_DIR=/work/target/python --entrypoint bash ghcr.io/pyo3/maturin:v1.17.0 -ec '
        rm -rf target/python/wheels
        cargo build --locked --release -p peersim-cli -p peersim-range
        maturin build --release --manifest-path python/Cargo.toml
    '
for version in ${PYTHON_VERSIONS:-3.10 3.14}; do
    docker run --rm -v "$PWD:/work:ro" -w /work/python -e PYTHONDONTWRITEBYTECODE=1 \
        -e PEERSIM_BIN=/work/target/python/release "python:$version-slim" sh -ec '
            pip install -q --root-user-action ignore --upgrade pip
            pip install -q --root-user-action ignore --group test /work/target/python/wheels/*.whl
            pytest -q -p no:cacheprovider tests
            cd /tmp
            echo peersim.peersim >allowed
            python -m mypy.stubtest --allowlist allowed peersim
        '
done
