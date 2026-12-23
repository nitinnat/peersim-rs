#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
output_dir=
script=compare.py
if [[ ${1:-} == --sweep ]]; then script=sweep.py; shift; fi
args=()
while (($#)); do
    if [[ $1 == --output ]]; then
        (($# >= 2)) || { echo "--output requires a directory" >&2; exit 2; }
        output_dir=$(mkdir -p "$2" && cd "$2" && pwd)
        args+=(--output /output)
        shift 2
    else
        args+=("$1")
        shift
    fi
done
oracle/prepare.sh --build
docker build -q -t peersim-fuzz conformance/fuzz >/dev/null
mounts=(-v "$PWD:/work")
# a linked worktree keeps its Git data outside the working directory
if [[ -f .git ]]; then
    git_dir=$(git rev-parse --path-format=absolute --git-common-dir)
    mounts+=(-v "$git_dir:$git_dir:ro")
fi
if [[ -n $output_dir ]]; then mounts+=(-v "$output_dir:/output"); fi
image_id=$(docker image inspect --format '{{.Id}}' peersim-fuzz)
container=$(docker run -d --rm --user "$(id -u):$(id -g)" "${mounts[@]}" -w /work \
    -e HOME=/tmp -e CARGO_HOME=/work/.cargo-home -e CARGO_TARGET_DIR=/work/target/conformance \
    -e PEERSIM_IMAGE_ID="$image_id" -e HOST_LOAD="$(uptime | sed 's/.*averages*: //')" \
    peersim-fuzz sleep infinity)
trap 'docker stop -t 1 "$container" >/dev/null' EXIT
docker exec "$container" cargo build --quiet --release --locked -p peersim-cli -p peersim-range
docker exec "$container" cc -O2 -Wall -o /tmp/launch bench/launch.c
docker exec "$container" python3 -B "bench/$script" ${args[@]+"${args[@]}"}
