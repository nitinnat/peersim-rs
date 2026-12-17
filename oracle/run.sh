#!/usr/bin/env bash
# Runs corpus entries through the Java oracle.
#
#   run.sh [--full | --check] [name...]
#
# default   write golden/<name>.digest
# --full    write the full trace to traces/<name>.trace, leaving golden/ alone
# --check   compare a fresh digest against golden/<name>.digest
#
# With no names, every entry runs. stdout and stderr of each run go to
# traces/<name>.stdout and traces/<name>.stderr.
set -euo pipefail
cd "$(dirname "$0")"

if [[ -z "${ORACLE_IN_CONTAINER:-}" ]]; then
	docker build -q -t peersim-oracle . >/dev/null
	exec docker run --rm --user "$(id -u):$(id -g)" -e ORACLE_IN_CONTAINER=1 \
		-v "$(cd .. && pwd)":/work -w /work/oracle peersim-oracle ./run.sh "$@"
fi

mode=golden
names=()
for arg in "$@"; do
	case "$arg" in
		--full) mode=full ;;
		--check) mode=check ;;
		-*) echo "unknown option $arg" >&2; exit 2 ;;
		*) names+=("$arg") ;;
	esac
done

# The bundled examples, used when the manifest does not list them.
builtin_manifest() {
	local e=vendor/peersim-1.0.5/example
	printf '%s\t%s\t%s\t%s\n' \
		example1 $e/config-example1.txt - - \
		example2 $e/config-example2.txt - - \
		example3 $e/config-example3.txt - - \
		edexample $e/config-edexample.txt 10000000 -
}

manifest=$( { [[ -f corpus/manifest.tsv ]] && cat corpus/manifest.tsv; echo; builtin_manifest; } \
	| awk -F'\t' '$1 != "" && $1 !~ /^#/ && !seen[$1]++')

for name in "${names[@]}"; do
	awk -F'\t' -v n="$name" '$1 == n { found = 1 } END { exit !found }' <<<"$manifest" \
		|| { echo "no manifest entry named $name" >&2; exit 2; }
done

mkdir -p traces golden
failed=0
while IFS=$'\t' read -r name config step extra; do
	if (( ${#names[@]} )) && [[ " ${names[*]} " != *" $name "* ]]; then continue; fi
	props=()
	[[ "$step" != - ]] && props+=("-Dtrace.step=$step")
	args=()
	[[ "$extra" != - ]] && read -r -a args <<<"$extra"
	out=traces/$name.digest
	if [[ $mode == full ]]; then
		out=traces/$name.trace
		props+=(-Dtrace.mode=full)
	fi
	start=$(date +%s%N)
	code=0
	rm -f "$out"
	java "${props[@]}" "-Dtrace.out=$out" trace.Main "$config" "${args[@]}" \
		>"traces/$name.stdout" 2>"traces/$name.stderr" || code=$?
	want=$(awk -F'\t' -v n="$name" '$1 == n { print $2 }' corpus/expected_errors.tsv 2>/dev/null)
	if [[ $code != "${want:-0}" ]]; then
		echo "FAIL  $name (java exited $code, expected ${want:-0}, see traces/$name.stderr)"
		failed=1
		continue
	fi
	# A config that fails while being parsed exits before the trace is opened.
	if [[ ! -f $out ]]; then
		echo "ok  $name  exit $code, no trace"
		continue
	fi
	ms=$(( ($(date +%s%N) - start) / 1000000 ))
	status=ok
	case $mode in
		golden) mv "$out" "golden/$name.digest"; out=golden/$name.digest ;;
		check) cmp -s "$out" "golden/$name.digest" || { status=DIFF; failed=1; } ;;
	esac
	echo "$status  $name  ${ms}ms  $(stat -c %s "$out") bytes  $(tail -n 1 "$out")"
done <<<"$manifest"
exit $failed
