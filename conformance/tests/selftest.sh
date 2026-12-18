#!/usr/bin/env bash
# Checks the runner itself: every stand-in in fake/ must get the verdicts its fault calls for.
set -uo pipefail
cd "$(dirname "$0")/.."

docker build -q -t peersim-oracle ../oracle >/dev/null
docker build -q -t peersim-conformance-test tests >/dev/null
entries=(cd_basic ed_basic err_brace_extra err_missing_param) # the third has no golden
brace_entries=(err_brace_duplicate err_brace_extra err_brace_orphan err_brace_unclosed)
failed=0

run() { # <fault or ""> <run.sh arguments...>
	./run.sh --image peersim-conformance-test --bin "tests/fake/peersim-fake${1:+.$1}" --timeout 5 "${@:2}"
}
check() { # <what> <expected> <actual>
	if [[ $2 == "$3" ]]; then echo "ok    $1"; else echo "FAIL  $1: expected '$2', got '$3'"; failed=1; fi
}
column() { awk -F'\t' -v c="$1" 'NR > 1 { printf "%s%s", sep, $c; sep = " " }'; }
verdicts() { # <fault> <expected exit status> <expected verdicts> <expected stderr column>
	local tsv status=0
	tsv=$(run "$1" --tsv "${entries[@]}") || status=$?
	check "${1:-correct}: verdicts" "$3" "$(column 2 <<<"$tsv")"
	check "${1:-correct}: stderr column" "$4" "$(column 8 <<<"$tsv")"
	check "${1:-correct}: exit status" "$2" "$status"
}

verdicts ""      0 "PASS PASS PASS PASS"                "- - ok ok"
verdicts trace   1 "TRACE TRACE PASS TRACE"             "- - ok ok"
verdicts notrace 1 "TRACE TRACE PASS TRACE"             "- - ok ok"
verdicts stdout  1 "STDOUT STDOUT STDOUT STDOUT"        "- - ok ok"
verdicts exit    1 "EXIT EXIT EXIT EXIT"                "- - ok ok"
verdicts crash   1 "CRASH CRASH CRASH CRASH"            "- - diff diff"
verdicts missing 1 "MISSING MISSING MISSING MISSING" "- - diff diff"
verdicts hang    1 "TIMEOUT TIMEOUT TIMEOUT TIMEOUT"    "- - diff diff"
verdicts stderr  1 "PASS PASS STDERR STDERR"            "- - diff diff"

brace_bad=$(run stderr --tsv "${brace_entries[@]}")
brace_status=$?
check "brace cases reject wrong stderr" "STDERR STDERR STDERR STDERR" "$(column 2 <<<"$brace_bad")"
check "brace stderr mismatch fails the run" 1 "$brace_status"

run "" --save out/selftest-good.tsv "${entries[@]}" >/dev/null
run trace --save out/selftest-bad.tsv --baseline out/selftest-good.tsv "${entries[@]}" >/dev/null
check "baseline: pass -> fail" "REGRESSION REGRESSION - REGRESSION" "$(column 3 <out/selftest-bad.tsv)"
grep -v err_brace out/selftest-bad.tsv >out/selftest-partial.tsv
check "baseline: fail -> pass, and an entry the baseline lacks" "fixed fixed new fixed" \
	"$(run "" --tsv --baseline out/selftest-partial.tsv "${entries[@]}" | column 3)"
check "baseline: fail -> fail is not a regression" "- - REGRESSION -" \
	"$(run stdout --tsv --baseline out/selftest-bad.tsv "${entries[@]}" | column 3)"

explained=$(run trace --explain ed_basic 2>&1)
want=$(diff <(sed '$d' out/explain/java/ed_basic.trace) <(sed '$d' out/explain/port/ed_basic.trace) | head -n 1)
check "explain: names the injected line" "first differing line: ${want%%c*}" "$(grep -o 'first differing line: [0-9]*' <<<"$explained")"
check "explain: status of an entry that agrees" 0 "$(run "" --explain err_brace_extra >/dev/null; echo $?)"
check "unknown entry" 2 "$(run "" nosuch >/dev/null; echo $?)"
exit $failed
