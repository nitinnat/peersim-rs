#!/usr/bin/env bash
# Conformance runner: how much of the oracle corpus does the Rust port reproduce?
#
#   conformance/run.sh [options] [entry...]        all manifest entries by default
#
#   --bin PATH          binary to test (default: `peersim` built from the workspace)
#   --jobs N            parallel runs (default: all cores)
#   --timeout SECS      per-entry limit (default 60)
#   --failed            list only entries that do not pass
#   --tsv               print the result as TSV instead of a table
#   --save FILE         also write the TSV to FILE (conformance/out/last.tsv is always written)
#   --baseline FILE     compare with a saved TSV: pass -> fail is flagged REGRESSION
#   --explain ENTRY     rerun ENTRY on both sides in full trace mode and show the first divergence
#   --refresh-oracle    rebuild the cached Java stdout/stderr even if nothing changed
#   --image IMAGE       container the port is built and run in (default rust:1)
#
# Paths must lie inside the project. Exit status: 0 all pass, 1 something fails, 2 the runner
# itself could not work (build failure, bad arguments, oracle not reproducing its goldens).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")

image=rust:1
refresh=
explain=
args=()
while (( $# )); do
	case $1 in
		-h|--help) sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p;}' "$0"; exit 0 ;;
		--image) image=$2; shift 2 ;;
		--refresh-oracle) refresh=--refresh; shift ;;
		--explain) explain=$2; args+=("$1" "$2"); shift 2 ;;
		*) args+=("$1"); shift ;;
	esac
done

in_container() { # <image> <traces dir overlaid on oracle/traces, or -> <workdir> <command...>
	local overlay=()
	if [[ $2 != - ]]; then
		mkdir -p "$2" "$root/oracle/traces"
		overlay=(-v "$2":/work/oracle/traces)
	fi
	docker run --rm --user "$(id -u):$(id -g)" -v "$root":/work ${overlay[@]+"${overlay[@]}"} -w "$3" \
		-e HOME=/tmp -e PEERSIM_COMPAT="${PEERSIM_COMPAT-1.0.5}" -e CONFORMANCE_MISSING_RE -e ORACLE_IN_CONTAINER=1 -e HOST_ROOT="$root" \
		-e CARGO_HOME=/work/.cargo-home -e CARGO_TARGET_DIR=/work/target/conformance \
		"$1" "${@:4}"
}

# The oracle scripts run with our own directory mounted over their scratch directory, so the
# cache and the --explain traces never race with anyone else using oracle/traces.
"$root/oracle/prepare.sh" --build
in_container peersim-oracle "$here/out/oracle" /work/oracle /work/conformance/lib/oracle-cache.sh $refresh
if [[ -n $explain ]]; then
	rm -rf "$here/out/explain"
	in_container peersim-oracle "$here/out/explain/java" /work/oracle ./run.sh --full "$explain" >&2 || true
fi

workdir=/work
[[ $PWD/ == "$root"/* ]] && workdir=/work${PWD#"$root"}
in_container "$image" - "$workdir" /work/conformance/lib/suite.sh ${args[@]+"${args[@]}"}
