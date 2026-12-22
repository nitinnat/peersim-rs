#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

version=peersim-1.0.5
archive_sha=8d98f0a39c74a88b4c8aba6a0fae4bb8eb19af09a0837686619adc4d365dff61
destination=vendor/$version

if [[ ! -d $destination ]]; then
    mkdir -p vendor
    scratch=$(mktemp -d vendor/.download.XXXXXXXX)
    trap 'rm -rf "$scratch"' EXIT
    if [[ -n ${PEERSIM_REFERENCE_ARCHIVE:-} ]]; then
        cp "$PEERSIM_REFERENCE_ARCHIVE" "$scratch/reference.zip"
    else
        curl -fsSL --retry 3 --max-time 120 \
            "https://downloads.sourceforge.net/project/peersim/$version.zip" \
            -o "$scratch/reference.zip"
    fi
    printf '%s  %s\n' "$archive_sha" "$scratch/reference.zip" | shasum -a 256 -c - >&2
    unzip -q "$scratch/reference.zip" -d "$scratch"
    mv -n "$scratch/$version" vendor/
fi

if [[ ${1:-} == --build ]]; then
    docker build -q -t peersim-oracle . >/dev/null
fi
