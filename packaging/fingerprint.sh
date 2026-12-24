#!/usr/bin/env bash
# Runs every corpus entry with the commands in a directory and prints hashes of all results, so
# that two builds can be compared with diff. Fails if a run does not match its Java golden.
#   packaging/fingerprint.sh dist/peersim-rs-v0.2.0-linux-x86_64
set -euo pipefail
bin=$(cd "$1" && pwd)
root=$(cd "$(dirname "$0")/.." && pwd)
"$root/oracle/prepare.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failed=0

# Commands run in an empty directory from which the relative paths in the configurations work.
run() { # <label> <command...>
	local label=$1
	code=0
	shift
	rm -rf "$scratch/run"
	mkdir "$scratch/run"
	cd "$scratch/run"
	ln -s "$root"/oracle/{corpus,vendor} "$root/crates" .
	"$@" >stdout 2>stderr </dev/null || code=$?
	if ((code > 1)); then
		echo "$label: exit code $code" >&2
		head -5 stderr >&2
		failed=1
	fi
	echo "$label exit $code"
	# The default seed is the current time.
	sed -E 's/^(Warning: Property random\.seed = )[0-9]+ /\1<TIME> /' stdout >stdout.fixed
	mv stdout.fixed stdout
	find . -type f | LC_ALL=C sort | xargs shasum -a 256 | sed "s|^|$label |"
}

while IFS=$'\t' read -r name config step extra; do
	args=()
	[[ $extra == - ]] || read -ra args <<<"$extra"
	trace=(--trace-out trace)
	[[ $step == - ]] || trace+=(--trace-step "$step")
	for compat in 1.0.5 ''; do
		export PEERSIM_COMPAT=$compat
		run "$name ${compat:-default} peersim" "$bin/peersim" "${trace[@]}" "$config" ${args[@]+"${args[@]}"}
		if [[ -n $compat && -f $root/oracle/golden/$name.digest ]] &&
			! "$bin/tracediff" "$root/oracle/golden/$name.digest" trace >&2; then
			echo "$name: the trace differs from Java" >&2
			failed=1
		fi
		run "$name ${compat:-default} checkconfig" "$bin/checkconfig" "$config" ${args[@]+"${args[@]}"}
	done
done < <(grep -vE '^(#|$)' "$root/oracle/corpus/manifest.tsv")
run "sweep rangesim" "$bin/rangesim" crates/peersim-range/tests/sweep.conf
((code == 0)) || failed=1
run "table rangesim peersim-plot" bash -ec '
	"$0/rangesim" --results table.csv corpus/configs/cd_basic.txt "range.k=init.rnd.k;2,5,20"
	"$0/peersim-plot" --y variance --log table.csv' "$bin"
((code == 0)) || failed=1
exit $failed
