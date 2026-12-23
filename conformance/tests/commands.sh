#!/usr/bin/env bash
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
bin=${PEERSIM_BIN_DIR:-/work/target/conformance/release}
cd "$work"
sweep() {
    local expected=$1 java_status=0 rust_status=0
    shift
    java peersim.rangesim.RangeSimulator "$@" >java.stdout 2>java.stderr || java_status=$?
    "$bin/rangesim" "$@" >rust.stdout 2>rust.stderr || rust_status=$?
    test "$java_status" -eq "$expected"
    test "$rust_status" -eq "$expected"
    diff -u java.stdout rust.stdout
    sed -i -e '/^At peersim\./d' -e '/^\s\+at peersim\./d' \
        -e 's/\(Exception in thread "main" java.lang.NullPointerException\): Cannot invoke .*$/\1/' java.stderr
    diff -u java.stderr rust.stderr
}

sweep_config=/work/crates/peersim-range/tests/sweep.conf
cycle_config=/work/oracle/corpus/configs/cd_basic.txt
sed -e '/^simulation.experiments /d' -e '/^range.b /d' -e '/^order.range /d' \
    "$sweep_config" >empty-range.conf
sweep 0 "$sweep_config"
sweep 0 "$cycle_config" simulation.cycles=3 simulation.timed-observers=avgo 'range.a=network.size;8,10'
sweep 1 "$cycle_config" 'range.a=network.size;'
sweep 1 "$sweep_config" 'order.range=a b' 'range.a=N;'
sweep 1 "$sweep_config" 'order.range=a b' 'range.b=UNUSED'
sweep 1 "$sweep_config" 'range.a=N;1:2:3'
sweep 1 "$sweep_config" 'range.a=N;1:missing'
sweep 1 "$sweep_config" 'range.a=N;1:2+'
sweep 1 "$sweep_config" 'range.a=N;1:1/0'
sweep 1 "$sweep_config" 'range.a=N;1:"text"'
sweep 1 "$sweep_config" 'order.range=a b' 'range.a=N;1:missing|"text"'
sweep 0 empty-range.conf 'range.a=N;18446744073709551616:1|0.5'
sweep 1 "$sweep_config" 'simulation.experiments="text"'
sweep 1 "$sweep_config" include.range=missing
sweep 0 "$cycle_config" 'range.a=network.size;4:3'
sweep 0 "$sweep_config" simulation.experiments=0 'range.b=UNUSED;,'
sweep 1 "$sweep_config" 'range.b=UNUSED;,'
sweep 0 "$sweep_config" simulation.experiments=1 'range.a=N;2' \
    'range.b=simulation.stdout;TaggedOutputStream,peersim.rangesim.TaggedOutputStream'
sweep 0 "$sweep_config" simulation.experiments=1 'range.a=N;2' \
    'range.b=simulation.stdout.ranges;outside\\rinside'

args=("$cycle_config" simulation.cycles=2 control.mem=MemoryObserver)
java peersim.Simulator "${args[@]}" >java.stdout 2>java.stderr
"$bin/peersim" "${args[@]}" >rust.stdout 2>rust.stderr
for file in java.stdout rust.stdout; do
    test "$(grep -Ec '^control\.mem: max=[0-9]+, total=[0-9]+, free=[0-9]+$' "$file")" -eq 2
    sed -i '/^control\.mem: /d' "$file"
done
diff -u java.stdout rust.stdout
echo "RangeSimulator and MemoryObserver checks passed"
