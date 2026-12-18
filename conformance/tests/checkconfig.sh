#!/usr/bin/env bash
set -euo pipefail
export scratch
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

compare() {
    local name=$1 config=$2 extra=$3 side code
    local -a cmd args=()
    [[ $extra == - ]] || read -ra args <<<"$extra"
    for side in java rust; do
        mkdir -p "$scratch/$name/$side"
        cd "$scratch/$name/$side"
        ln -s /work/oracle/corpus corpus
        if [[ $side == java ]]; then
            cmd=(java -Xmx512m peersim.config.CheckConfig)
        else
            cmd=(/work/target/conformance/release/checkconfig)
        fi
        code=0
        timeout 30 "${cmd[@]}" "/work/oracle/$config" "${args[@]}" >stdout 2>stderr || code=$?
        if ((code > 1)); then echo "$name: $side exit $code" >&2; return 1; fi
        echo "$code" >status
        # The default seed is the current time in milliseconds.
        sed -i -E 's/^(Warning: Property random\.seed = )[0-9]+ (\(DEFAULT\))$/\1<TIME> \2/' stdout
    done
    cd "$scratch/$name"
    diff -ru --no-dereference java rust
}
export -f compare
awk -F'\t' 'NF && !/^#/ {printf "%s%c%s%c%s%c", $1,0,$2,0,$4,0}' /work/oracle/corpus/manifest.tsv |
    xargs -0 -n3 -P 6 bash -ec 'compare "$@"' checkconfig
count=$(find "$scratch" -mindepth 1 -maxdepth 1 -type d | wc -l)
test "$count" -eq "$(grep -vcE '^(#|$)' /work/oracle/corpus/manifest.tsv)"
echo "CheckConfig: $count entries matched"
