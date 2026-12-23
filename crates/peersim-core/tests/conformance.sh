#!/usr/bin/env bash
# Runs corpus entries through the Rust `peersim` binary and compares each with the oracle:
# digest trace against oracle/golden, stdout against oracle/traces/<name>.stdout, and the
# exit status against oracle/corpus/expected_errors.tsv.
#
#   conformance.sh [--passing] [name...]
#
# With no names every manifest entry runs. --passing runs the entries listed in
# passing.txt next to this script and is the regression check: it fails if any of them fails.
# From the host this starts the rust:1 container and builds first.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)

if [[ -z "${CONFORMANCE_IN_CONTAINER:-}" ]]; then
	exec docker run --rm -v "$root":/work -w /work -e CARGO_HOME=/work/.cargo-home \
		-e CARGO_TARGET_DIR=/work/target/peersim-core -e CONFORMANCE_IN_CONTAINER=1 rust:1 \
		bash -c 'cargo build -q --release -p peersim-cli && crates/peersim-core/tests/conformance.sh "$@"' -- "$@"
fi

bin=${CARGO_TARGET_DIR:-$root/target}/release/peersim
out=${CARGO_TARGET_DIR:-$root/target}/conformance
mkdir -p "$out"
cd "$root/oracle"

names=()
for arg in "$@"; do
	if [[ $arg == --passing ]]; then
		mapfile -t names < <(grep -v '^#' "$here/passing.txt")
	else
		names+=("$arg")
	fi
done

pass=0
fail=0
while IFS=$'\t' read -r name config step extra; do
	[[ -z $name || $name == \#* ]] && continue
	if (( ${#names[@]} )) && [[ " ${names[*]} " != *" $name "* ]]; then continue; fi
	args=(--trace-out "$out/$name.digest")
	[[ $step != - ]] && args+=(--trace-step "$step")
	args+=("$config")
	[[ $extra != - ]] && read -r -a more <<<"$extra" && args+=("${more[@]}")
	rm -f "$out/$name.digest"
	"$bin" "${args[@]}" >"$out/$name.stdout" 2>"$out/$name.stderr"
	code=$?
	want=$(awk -F'\t' -v n="$name" '$1 == n { print $2 }' corpus/expected_errors.tsv)
	why=
	if [[ $code != "${want:-0}" ]]; then
		why="exit $code, expected ${want:-0}: $(tail -n 1 "$out/$name.stderr")"
	elif [[ -f golden/$name.digest ]] && ! cmp -s "$out/$name.digest" "golden/$name.digest"; then
		why="trace differs"
	elif [[ ! -f golden/$name.digest && -f $out/$name.digest ]]; then
		why="wrote a trace where the oracle writes none"
	elif [[ -f traces/$name.stdout ]] && ! cmp -s "$out/$name.stdout" "traces/$name.stdout"; then
		why="stdout differs"
	fi
	if [[ -z $why ]]; then
		echo "PASS  $name"
		pass=$((pass + 1))
	else
		echo "FAIL  $name  $why"
		fail=$((fail + 1))
	fi
done <corpus/manifest.tsv
echo "$pass passed, $fail failed"
(( fail == 0 ))
