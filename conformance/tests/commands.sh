#!/usr/bin/env bash
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
bin=/work/target/conformance/release
cd "$work"
sweep() {
    java peersim.rangesim.RangeSimulator "$@" >java.stdout 2>java.stderr
    "$bin/rangesim" "$@" >rust.stdout 2>rust.stderr
    diff -u java.stdout rust.stdout
    diff -u java.stderr rust.stderr
}

sweep /work/crates/psrange/tests/sweep.conf
sweep /work/oracle/corpus/configs/cd_basic.txt simulation.cycles=3 simulation.timed-observers=avgo 'range.a=network.size;8,10'

args=(/work/oracle/corpus/configs/cd_basic.txt simulation.cycles=2 control.mem=MemoryObserver)
java peersim.Simulator "${args[@]}" >java.stdout 2>java.stderr
"$bin/peersim" "${args[@]}" >rust.stdout 2>rust.stderr
for file in java.stdout rust.stdout; do
    test "$(grep -Ec '^control\.mem: max=[0-9]+, total=[0-9]+, free=[0-9]+$' "$file")" -eq 2
    sed -i '/^control\.mem: /d' "$file"
done
diff -u java.stdout rust.stdout
echo "RangeSimulator and MemoryObserver checks passed"
