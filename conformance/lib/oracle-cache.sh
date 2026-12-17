#!/usr/bin/env bash
# Runs inside the oracle image with the cache directory mounted as oracle/traces. Fills it with
# the Java stdout and stderr of every manifest entry, through oracle/run.sh --check, which also
# proves that the oracle still reproduces every golden and expected exit code. The cache is
# reused until the JDK, the harness, the jars or anything the runs read changes.
set -euo pipefail
cd /work/oracle

key=$( { java -version 2>&1
	find /oracle/src /oracle/lib run.sh corpus golden vendor/peersim-1.0.5/example -type f -print0 \
		| LC_ALL=C sort -z | xargs -0 sha256sum
} | sha256sum | cut -d' ' -f1)
[[ ${1:-} != --refresh && -f traces/KEY && $(<traces/KEY) == "$key" ]] && exit 0

echo "conformance: running the Java oracle over the corpus (cached afterwards)" >&2
find traces -mindepth 1 -delete
if ! awk -F'\t' '$1 != "" && $1 !~ /^#/ { print $1 }' corpus/manifest.tsv \
	| xargs -P "$(nproc)" -n 4 ./run.sh --check >traces/run.log 2>&1; then
	grep -v '^ok ' traces/run.log >&2
	echo "conformance: the oracle does not reproduce its own goldens; nothing to compare against" >&2
	exit 2
fi
echo "$key" >traces/KEY
