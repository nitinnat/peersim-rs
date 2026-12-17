#!/usr/bin/env bash
# Self-checks of the trace harness on the four bundled examples:
# determinism, seed sensitivity, non-perturbation of stdout, hash and digest
# consistency, and that every RNG draw routes through next(int).
# Scratch output goes to traces/verify/.
set -euo pipefail
cd "$(dirname "$0")"

if [[ -z "${ORACLE_IN_CONTAINER:-}" ]]; then
	docker build -q -t peersim-oracle . >/dev/null
	exec docker run --rm --user "$(id -u):$(id -g)" -e ORACLE_IN_CONTAINER=1 \
		-v "$(cd .. && pwd)":/work -w /work/oracle peersim-oracle ./verify.sh "$@"
fi

dir=traces/verify
rm -rf $dir
mkdir -p $dir
failed=0
check() {
	if "${@:2}"; then echo "ok    $1"; else echo "FAIL  $1"; failed=1; fi
}
ms() { echo $(( ($(date +%s%N) - $1) / 1000000 )); }

traced() { # <name> <mode> <out> [extra args...]
	local step=()
	[[ $1 == edexample ]] && step=(-Dtrace.step=10000000)
	java "${step[@]}" -Dtrace.mode="$2" -Dtrace.out="$3" trace.Main \
		"vendor/peersim-1.0.5/example/config-$1.txt" "${@:4}" 2>/dev/null
}

d_lines_match() { # <full trace> <digest>: every D line hashes the right prefix, ending on a dump
	local seq time records sha
	while read -r _ seq time records sha; do
		[[ $(head -n "$records" "$1" | sha256sum | cut -d' ' -f1) == "$sha" ]] || return 1
		# the checkpoint containing line <records> is <seq>/<time>, and the next line starts something else
		[[ $(head -n "$records" "$1" | grep '^C ' | tail -n 1 | cut -d' ' -f1-3) == "C $seq $time" ]] || return 1
		[[ $(sed -n "$((records + 1))p" "$1") != [NP]\ * ]] || return 1
	done < <(grep '^D ' "$2")
	[[ $(grep -c '^D ' "$2") == $(grep -c '^C ' "$1") ]]
}

for name in example1 example2 example3 edexample; do
	p=$dir/$name
	t=$(date +%s%N); java peersim.Simulator "vendor/peersim-1.0.5/example/config-$name.txt" >$p.plain.stdout 2>/dev/null; plain_ms=$(ms $t)
	t=$(date +%s%N); traced $name full $p.full1 >$p.full1.stdout; full_ms=$(ms $t)
	traced $name full $p.full2 >/dev/null
	t=$(date +%s%N); traced $name digest $p.digest >$p.digest.stdout; digest_ms=$(ms $t)
	traced $name full $p.seed random.seed=42 >/dev/null
	echo "== $name: untraced ${plain_ms}ms, digest ${digest_ms}ms ($(stat -c %s $p.digest) bytes)," \
		"full ${full_ms}ms ($(stat -c %s $p.full1) bytes, $(wc -l <$p.full1) lines)"

	check "two full traces are byte-identical" cmp -s $p.full1 $p.full2
	check "random.seed=42 gives a different trace" bash -c "! cmp -s $p.full1 $p.seed"
	check "stdout under full tracing equals untraced stdout" cmp -s $p.plain.stdout $p.full1.stdout
	check "stdout under digest tracing equals untraced stdout" cmp -s $p.plain.stdout $p.digest.stdout
	check "O records reproduce stdout" cmp -s $p.plain.stdout <(grep '^O' $p.full1 | cut -c3-)
	check "Z hash equals sha256sum of the preceding bytes" \
		[ "$(head -n -1 $p.full1 | sha256sum | cut -d' ' -f1)" == "$(tail -n 1 $p.full1 | cut -d' ' -f3)" ]
	check "Z record count equals the number of preceding lines" \
		[ "$(( $(wc -l <$p.full1) - 1 ))" == "$(tail -n 1 $p.full1 | cut -d' ' -f2)" ]
	check "digest Z equals full Z" [ "$(tail -n 1 $p.digest)" == "$(tail -n 1 $p.full1)" ]
	check "every D line matches the full trace ($(grep -c '^D ' $p.digest) checkpoints)" d_lines_match $p.full1 $p.digest
	check "digest equals golden/$name.digest" cmp -s $p.digest golden/$name.digest
	echo "   record counts: $(cut -c1 $p.full1 | sort | uniq -c | awk '{printf "%s=%s ", $2, $1}')"
done

echo "== RNG routing"
java trace.RandomRoutingCheck || failed=1
exit $failed
