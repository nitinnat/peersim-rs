#!/usr/bin/env bash
# Differential fuzzer: generated configs through the Java oracle and the Rust port.
#
#   conformance/fuzz/run.sh run --seed S [--count N] [--start I] [--time SECS] [--jobs J] [--minimize M]
#       Runs cases S:I .. S:I+N-1 (default 1000 from 0) on both sides and compares exit code,
#       stdout, digest trace and generated files. Results go to out/S/results.tsv. A rerun
#       with the same seed skips the rows already there, so an interrupted run resumes and a
#       larger --count extends it. --time stops starting new cases after SECS seconds.
#       Diverging cases are kept in out/S/diverging; up to M per signature (default 2) are
#       minimized into out/S/minimized, each with an .explain file: the first differing
#       stdout line and the tracediff of the two full traces.
#   conformance/fuzz/run.sh show CASE               print a case
#   conformance/fuzz/run.sh one [--explain] [--keep] [--random-seed N] [--untraced] [--timeout SECS] CASE...
#       Compare cases, optionally fixing the simulation seed. Exit 1 if any differs or is skipped.
#       Use --untraced for configs that set random or simulation.eventqueue.
#       --timeout applies the same time limit to each run and disables automatic retries.
#   conformance/fuzz/run.sh minimize CASE           shrink one diverging case
#   conformance/fuzz/run.sh recheck S...            rerun the diverging cases recorded for seeds
#
# CASE is seed:index, or the path (inside the project) of a saved case: FILE with FILE.argv
# and FILE.step next to it. Verdicts: match, invalid_both (both sides fail alike), diverge,
# skip_unsupported (docs/QUIRKS.md "Not reproduced"), skip_nondet (Java differs from itself
# or has no seed), skip_jvm (OutOfMemoryError, StackOverflowError), skip_timeout (reference did not finish).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
[[ ${1:-} == -h || ${1:-} == --help || $# == 0 ]] && { sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p;}' "$0"; exit 0; }

docker build -q -t peersim-oracle "$root/oracle" >/dev/null
docker build -q -t peersim-fuzz "$here" >/dev/null
args=()
for a in "$@"; do
	[[ $a != /* && -e $a ]] && a=$PWD/$a
	[[ $a == "$root"/* ]] && a=/work/${a#"$root"/}
	args+=("$a")
done
exec docker run --rm --init --user "$(id -u):$(id -g)" -v "$root":/work -w /work/conformance/fuzz \
	-e HOME=/tmp -e CARGO_HOME=/work/.cargo-home -e CARGO_TARGET_DIR=/work/target/fuzz -e FUZZ_PORT_BIN \
	--tmpfs /tmp:exec,size=4g peersim-fuzz bash -c '
		(cd /work && cargo build --release --quiet -p peersim-cli --bin peersim \
			&& cargo build --release --quiet -p pstrace --bin tracediff) >&2 || { echo "fuzz: cannot build the port" >&2; exit 2; }
		exec python3 -B fuzz.py "$@"' fuzz "${args[@]}"
