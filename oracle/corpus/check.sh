#!/usr/bin/env bash
# Runs every manifest entry twice against the unmodified PeerSim jar and
# checks exit codes, non-empty and repeatable stdout, and (for err_*
# entries) the exit code and stderr pattern listed in expected_errors.tsv.
#
# Run inside the JDK container with oracle/ as the working directory:
#   oracle/prepare.sh
#   docker run --rm -v "$PWD":/work -w /work/oracle eclipse-temurin:21-jdk corpus/check.sh [out-dir] [name...]
set -uo pipefail
V=vendor/peersim-1.0.5
CP=$V/peersim-1.0.5.jar:$V/jep-2.3.0.jar:$V/djep-1.0.0.jar
out=${1:-/tmp/corpus-check}
shift || true
mkdir -p "$out"
fail=0
total=0
start=$(date +%s)
while IFS=$'\t' read -r name config step extra; do
	[[ -z "$name" || "$name" == \#* ]] && continue
	if (( $# )) && [[ " $* " != *" $name "* ]]; then continue; fi
	args=()
	[[ "$extra" != - ]] && read -r -a args <<<"$extra"
	t0=$(date +%s%N)
	java -cp $CP peersim.Simulator "$config" "${args[@]}" >"$out/$name.out" 2>"$out/$name.err"
	rc=$?
	t1=$(date +%s%N)
	java -cp $CP peersim.Simulator "$config" "${args[@]}" >"$out/$name.out2" 2>"$out/$name.err2"
	rc2=$?
	total=$((total + 1))
	msg=
	[[ $rc != "$rc2" ]] && msg+=" exit-differs($rc,$rc2)"
	cmp -s "$out/$name.out" "$out/$name.out2" || msg+=" stdout-differs"
	if [[ $name == err_* ]]; then
		exp=$(awk -F'\t' -v n="$name" '$1 == n' corpus/expected_errors.tsv)
		if [[ -z "$exp" ]]; then
			msg+=" no-expectation"
		else
			erc=$(cut -f2 <<<"$exp")
			pat=$(cut -f3 <<<"$exp")
			[[ $rc != "$erc" ]] && msg+=" exit=$rc(expected $erc)"
			grep -qE -- "$pat" "$out/$name.err" || msg+=" stderr-lacks[$pat]"
		fi
	else
		[[ $rc != 0 ]] && msg+=" exit=$rc"
		[[ -s "$out/$name.out" ]] || msg+=" empty-stdout"
		grep -q "Exception" "$out/$name.err" && msg+=" exception-on-stderr"
	fi
	[[ -n "$msg" ]] && fail=$((fail + 1))
	printf '%-34s %5d ms %7d bytes %s\n' "$name" $(( (t1 - t0) / 1000000 )) "$(stat -c %s "$out/$name.out")" "${msg:- ok}"
done < corpus/manifest.tsv
echo "$total entries, $fail failed, $(( $(date +%s) - start )) s for two passes"
exit $(( fail > 0 ))
