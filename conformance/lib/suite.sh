#!/usr/bin/env bash
# Runs inside the Rust container, started by conformance/run.sh, which documents the options.
set -euo pipefail
export LC_ALL=C

root=/work
oracle=$root/oracle
out=$root/conformance/out
cache=$out/oracle
# A failing run whose stderr matches this is reported as MISSING instead of by its symptom.
missing_re=${CONFORMANCE_MISSING_RE:-not (yet )?implemented|unimplemented}

die() { echo "conformance: $*" >&2; exit 2; }
container_path() { # a host path inside the project, or a path relative to the caller's directory
	local path=$1
	[[ $path == "$HOST_ROOT"/* ]] && path=$root/${path#"$HOST_ROOT"/}
	[[ $path == /* ]] || path=$PWD/$path
	echo "$path"
}

bin=
jobs=$(nproc)
timeout=60
format=table
failed_only=
save=
baseline=
explain=
names=()
while (( $# )); do
	case $1 in
		--bin) bin=$(container_path "$2"); shift 2 ;;
		--jobs) jobs=$2; shift 2 ;;
		--timeout) timeout=$2; shift 2 ;;
		--failed) failed_only=1; shift ;;
		--tsv) format=tsv; shift ;;
		--save) save=$(container_path "$2"); shift 2 ;;
		--baseline) baseline=$(container_path "$2"); shift 2 ;;
		--explain) explain=$2; shift 2 ;;
		-*) die "unknown option $1" ;;
		*) names+=("$1"); shift ;;
	esac
done
[[ -z $baseline || -f $baseline ]] || die "no baseline file $baseline"

manifest=$(awk -F'\t' '$1 != "" && $1 !~ /^#/' "$oracle/corpus/manifest.tsv")
for name in "${names[@]}" $explain; do
	awk -F'\t' -v n="$name" '$1 == n { found = 1 } END { exit !found }' <<<"$manifest" \
		|| die "no manifest entry named $name"
done

build() { # <package> <binary>
	(cd $root && cargo build --release --quiet -p "$1" --bin "$2") >&2 || die "cannot build $2"
}
build peersim-trace tracediff
tracediff=$CARGO_TARGET_DIR/release/tracediff
if [[ -z $bin ]]; then
	build peersim-cli peersim
	bin=$CARGO_TARGET_DIR/release/peersim
fi
[[ -x $bin ]] || die "$bin is not an executable"

expected() { # <name> <column of expected_errors.tsv>
	awk -F'\t' -v n="$1" -v c="$2" '$1 == n { print $c }' "$oracle/corpus/expected_errors.tsv"
}

clip() { tr '\t' ' ' | cut -c1-"${1:-120}"; }
first_line() { { grep -a -m1 . "$1" || true; } | clip; }
last_line() { { grep -a . "$1" || true; } | tail -n 1 | clip; }
panic() { # the panic location and message, or failing that the first line
	local text
	text=$({ grep -a -m1 -A1 'panicked at' "$1" || true; } | paste -sd' ' | clip 160)
	echo "${text:-$(first_line "$1")}"
}

first_difference() { # <expected file> <actual file>
	awk -v A="$1" -v B="$2" '
		function shown(s) { return "\"" (from > 1 ? "..." : "") substr(s, from, 80) "\"" }
		BEGIN {
			for (n = 1; ; n++) {
				ra = (getline a < A); rb = (getline b < B)
				if (ra <= 0 || rb <= 0 || a != b) break
			}
			for (from = 1; substr(a, from, 1) == substr(b, from, 1) && from <= length(a); from++);
			from = from > 40 ? from - 30 : 1
			if (ra <= 0 && rb <= 0) print "the final line terminator differs"
			else if (ra <= 0) print "line " n ": expected end of output, got " shown(b)
			else if (rb <= 0) print "line " n ": output ends, expected " shown(a)
			else print "line " n ": expected " shown(a) ", got " shown(b)
		}' | tr '\t' ' '
}

trace_difference() { # <tracediff output of golden (a) against port (b)>
	awk 'NR == 2 { r = $0 }
		/^  a: time/ { r = r " at time " $3 }
		/^  a: no such/ { r = r ", which the golden does not have" }
		/^  b: no such/ { r = r ", where the port'"'"'s trace has already ended" }
		/^last matching checkpoint: seq/ { r = r " (last matching: seq " $5 " time " $7 ")" }
		END { print r }' "$1" | clip 200
}

run_port() { # <timeout> <output prefix> <trace mode> <config> <step> <extra>; prints the exit code
	local cmd=("$bin" --trace-out "$2.trace" --trace-mode "$3") args code=0
	[[ $5 != - ]] && cmd+=(--trace-step "$5")
	cmd+=("$4")
	[[ $6 != - ]] && { read -r -a args <<<"$6"; cmd+=("${args[@]}"); }
	(cd "$oracle" && exec timeout -k 2 "$1" "${cmd[@]}") >"$2.stdout" 2>"$2.stderr" </dev/null || code=$?
	echo $code
}

timed_out() { (( $1 == 124 || $1 == 137 )); }

run_entry() { # <name> <config> <step> <extra>; leaves one TSV row in $out/run/<name>.result
	local name=$1 p=$out/run/$1 start=${EPOCHREALTIME/./}
	rm -f "$p".*
	local code want regex
	code=$(run_port "$timeout" "$p" digest "$2" "$3" "$4")
	local ms=$(( (${EPOCHREALTIME/./} - start) / 1000 ))
	want=$(expected "$name" 2); want=${want:-0}
	regex=$(expected "$name" 3)

	local verdict=PASS stdout=ok trace=- stderr=- reasons=() abnormal=
	if timed_out "$code"; then
		verdict=TIMEOUT
		reasons+=("no exit within ${timeout}s")
	elif [[ $code != "$want" ]]; then
		verdict=EXIT
		abnormal=$(last_line "$p.stderr")
		abnormal="exit $code, expected $want${abnormal:+: $abnormal}"
		if (( code == 101 || code > 128 )); then
			verdict=CRASH
			abnormal="crash (exit $code): $(panic "$p.stderr")"
		fi
	fi
	if ! cmp -s "$cache/$name.stdout" "$p.stdout"; then
		stdout=diff
		[[ $verdict == PASS ]] && verdict=STDOUT
		reasons+=("stdout: $(first_difference "$cache/$name.stdout" "$p.stdout")")
	fi
	if [[ -f $oracle/golden/$name.digest ]]; then
		local status=0
		if [[ ! -f $p.trace ]]; then
			trace=none
			reasons+=("trace: none written")
		else
			"$tracediff" "$oracle/golden/$name.digest" "$p.trace" >"$p.tracediff" 2>&1 || status=$?
			case $status in
				0) trace=ok ;;
				1) trace=diff; reasons+=("trace: $(trace_difference "$p.tracediff")") ;;
				*) trace=bad; reasons+=("trace: unreadable, $(first_line "$p.tracediff")") ;;
			esac
		fi
		[[ $trace != ok && $verdict == PASS ]] && verdict=TRACE
	fi
	if [[ $name == err_* && -z $regex ]]; then
		stderr=diff
		[[ $verdict == PASS ]] && verdict=STDERR
		reasons+=("expected stderr regex is missing")
	elif [[ -n $regex ]]; then
		stderr=ok
		if ! grep -a -Eq -- "$regex" "$p.stderr"; then
			stderr=diff
			[[ $verdict == PASS ]] && verdict=STDERR
			reasons+=("stderr does not match /$regex/")
		fi
	fi
	if [[ $verdict != PASS && $verdict != TIMEOUT ]] && grep -a -Eiq -- "$missing_re" "$p.stderr"; then
		verdict=MISSING
		abnormal="missing component: $({ grep -a -Ei -m1 -- "$missing_re" "$p.stderr" || true; } | clip)"
	fi
	# After an abnormal end the differences in stdout and trace are only its consequences.
	case $verdict in
		TIMEOUT) reasons=("${reasons[0]}") ;;
		MISSING|CRASH) reasons=("$abnormal") ;;
		EXIT) reasons=("$abnormal" "${reasons[@]}") ;;
	esac

	local reason=
	(( ${#reasons[@]} )) && reason=$(printf '; %s' "${reasons[@]}")
	printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$name" "$verdict" "$code" "$want" "$stdout" "$trace" \
		"$stderr" "$ms" "${reason:2}" >"$p.result"
}

explain_entry() { # <name> <config> <step> <extra>
	local name=$1 java=$out/explain/java/$1 port=$out/explain/port/$1 failed=0
	mkdir -p "$out/explain/port"
	local code want
	code=$(run_port "$((timeout * 10))" "$port" full "$2" "$3" "$4")
	want=$(expected "$name" 2); want=${want:-0}

	echo "== $name: $2, trace.step $3, extra arguments $4"
	echo "   Java (a): ${java#$root/}.{trace,stdout,stderr}   port (b): ${port#$root/}.{trace,stdout,stderr}"
	echo
	if [[ $code == "$want" ]]; then
		echo "exit code: $code on both sides"
	else
		echo "exit code: port $code, Java $want"
		failed=1
	fi
	if cmp -s "$java.stdout" "$port.stdout"; then
		echo "stdout: equal"
	else
		echo "stdout: $(first_difference "$java.stdout" "$port.stdout")"
		failed=1
	fi
	echo "stderr, first line: Java \"$(first_line "$java.stderr")\""
	echo "                    port \"$(first_line "$port.stderr")\""
	echo
	if [[ ! -f $java.trace ]]; then
		echo "trace: Java fails while parsing this config and writes no trace"
	elif [[ ! -f $port.trace ]]; then
		echo "trace: the port wrote no trace"
		failed=1
	else
		echo "trace: tracediff, a = Java, b = port"
		"$tracediff" "$java.trace" "$port.trace" 2>&1 | sed 's/^/  /' || failed=1
	fi
	return $failed
}

if [[ -n $explain ]]; then
	IFS=$'\t' read -r name config step extra < <(awk -F'\t' -v n="$explain" '$1 == n' <<<"$manifest")
	explain_entry "$name" "$config" "$step" "$extra" && exit 0 || exit 1
fi

selected=$manifest
if (( ${#names[@]} )); then
	selected=$(awk -F'\t' -v names=" ${names[*]} " 'index(names, " " $1 " ")' <<<"$manifest")
fi

mkdir -p "$out/run"
started=${EPOCHREALTIME/./}
running=0
while IFS=$'\t' read -r name config step extra; do
	run_entry "$name" "$config" "$step" "$extra" &
	if (( ++running >= jobs )); then
		wait -n || true
		running=$((running - 1))
	fi
done <<<"$selected"
wait || true
seconds=$(( (${EPOCHREALTIME/./} - started) / 100000 ))

# entry verdict change exit want_exit stdout trace stderr ms reason
header=$'entry\tverdict\tchange\texit\twant_exit\tstdout\ttrace\tstderr\tms\treason'
rows=$(while IFS=$'\t' read -r name _; do
	if [[ -f $out/run/$name.result ]]; then
		cat "$out/run/$name.result"
	else
		printf '%s\tERROR\t-\t-\t-\t-\t-\t0\tthe runner failed on this entry\n' "$name"
	fi
done <<<"$selected" | awk -F'\t' -v OFS='\t' -v baseline="$baseline" '
	BEGIN { while (baseline != "" && (getline line < baseline) > 0) { split(line, f, "\t"); before[f[1]] = f[2] } }
	{
		change = "-"
		if (baseline != "") {
			if (!($1 in before)) change = "new"
			else if (before[$1] == "PASS" && $2 != "PASS") change = "REGRESSION"
			else if (before[$1] != "PASS" && $2 == "PASS") change = "fixed"
		}
		print $1, $2, change, $3, $4, $5, $6, $7, $8, $9
	}')

tsv=$(echo "$header"; echo "$rows")
echo "$tsv" >"$out/last.tsv"
[[ -n $save ]] && echo "$tsv" >"$save"

if [[ $format == tsv ]]; then
	echo "$tsv"
else
	awk -F'\t' -v failed_only="$failed_only" -v baseline="$baseline" '
		BEGIN { format = "%-28s %-8s" (baseline != "" ? " %-11s" : "%.0s") " %-7s %s\n"
			printf format, "ENTRY", "VERDICT", "CHANGE", "STDERR", "REASON" }
		failed_only && $2 == "PASS" && $8 != "diff" { next }
		{ printf format, $1, $2, $3, $8, $10 }' <<<"$rows"
	awk -F'\t' -v seconds="$seconds" -v baseline="$baseline" '
		{ n++; verdicts[$2]++; changes[$3]++ }
		END {
			printf "\n%d entries: %d pass, %d fail", n, verdicts["PASS"], n - verdicts["PASS"]
			split("MISSING CRASH TIMEOUT EXIT STDERR STDOUT TRACE ERROR", order, " ")
			for (i = 1; i in order; i++) if (verdicts[order[i]]) detail = detail ", " order[i] " " verdicts[order[i]]
			if (detail != "") printf " (%s)", substr(detail, 3)
			if (baseline != "") printf "; against the baseline: %d regressions, %d fixed, %d new", \
				changes["REGRESSION"], changes["fixed"], changes["new"]
			printf "; %d.%ds\n", seconds / 10, seconds % 10
		}' <<<"$rows"
fi
! grep -qv $'^[^\t]*\tPASS\t' <<<"$rows"
