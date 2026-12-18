#!/usr/bin/env bash
set -euo pipefail

rust=${1:-/work/target/conformance/release/peersim}
configs=$(cd "$(dirname "$0")/../../oracle/corpus/configs" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

compare() {
    local mode=$1 config=$2 step=$3 size=$4
    shift 4

    if ! timeout 60 java -Xmx1g -Dtrace.out=java.trace -Dtrace.mode=full \
        -Dtrace.step="$step" trace.Main "$configs/$config.txt" "$@" >java.stdout 2>java.stderr; then
        cat java.stderr >&2
        return 1
    fi
    if ! timeout 60 "$rust" --trace-out rust.trace --trace-mode full \
        --trace-step "$step" "$configs/$config.txt" "$@" >rust.stdout 2>rust.stderr; then
        cat rust.stderr >&2
        return 1
    fi

    test -s java.stdout
    diff -u java.stdout rust.stdout
    test -s java.trace
    cmp java.trace rust.trace
    awk -v mode="$mode" -v size="$size" '
        function check_checkpoint() {
            if (checkpoints > 1 && arrivals == 2)
                replacements++
        }
        $1 == "C" {
            check_checkpoint()
            if ($4 != size)
                bad_size = 1
            checkpoints++
            arrivals = 0
        }
        $1 == "N" {
            if (checkpoints > 1 && !($3 in seen))
                newcomers[$3] = 1
            if (seen[$3] != checkpoints - 1)
                arrivals++
            seen[$3] = checkpoints
        }
        $1 == "Z" { complete = 1 }
        END {
            check_checkpoint()
            printf "%s: %d checkpoints, %d with two replacements, %d distinct newcomers\n",
                mode, checkpoints, replacements, length(newcomers)
            if (!complete || bad_size || checkpoints < 100 || replacements < 99 || length(newcomers) < 198)
                exit 1
        }
    ' java.trace
}

compare cycle churn_newscast 1 80 simulation.cycles=100 \
    control.dn1.add=-2 control.dn1.from=1 control.dn1.until=100 \
    control.dn2.add=2 control.dn2.from=1 control.dn2.until=100
compare event ed_churn 1000 50 simulation.endtime=100000 \
    control.dn1.add=-2 control.dn1.from=100 control.dn1.until=100000 \
    control.dn2.add=2 control.dn2.from=200 control.dn2.step=1000
