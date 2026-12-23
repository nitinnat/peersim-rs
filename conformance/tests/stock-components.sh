#!/usr/bin/env bash
set -euo pipefail
# Run in peersim-conformance-test with the repository mounted at /work and a release build.
cd /work
bin=${PEERSIM_BIN_DIR:-/work/target/conformance/release}
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

java conformance/tests/StockComponents.java /oracle/lib/peersim-1.0.5.jar |
    LC_ALL=C sort >"$scratch/stock.tsv"
test -s "$scratch/stock.tsv"
cargo run --locked --offline --quiet --release -p peersim-core --example stock_registry <"$scratch/stock.tsv"

cd "$scratch"
compare() {
    echo "Comparing $1"
    shift
    java peersim.Simulator "$@" >java.stdout 2>java.stderr
    "$bin/peersim" "$@" >rust.stdout 2>rust.stderr
    diff -u java.stdout rust.stdout
    diff -u java.stderr rust.stderr
}

configs=/work/oracle/corpus/configs
while IFS=$'\t' read -r class role; do
    case "$role" in
        node) compare "$class" "$configs/cd_basic.txt" "network.node=$class" ;;
        eventqueue) compare "$class" "$configs/ed_eventqueue_params.txt" "simulation.eventqueue=$class" ;;
        stdout) compare "$class" "$configs/cd_tagged_stdout.txt" "simulation.stdout=$class" ;;
        random) compare "$class" "$configs/cd_basic.txt" "random=$class" ;;
    esac
done <stock.tsv
compare NextCycleEvent "$configs/ed_basic.txt" init.sch.nextcycle=NextCycleEvent

# ObjectOutputStream block data containing four routers and six upper-triangle distances.
matrix_header='\254\355\000\005'
matrix_data='\000\000\000\004\000\000\000\002\000\000\000\004\000\000\000\006\000\000\000\010\000\000\000\012\000\000\000\014'
matrix_args=("$configs/ed_e2e.txt" init.king=TriangularMatrixParser init.king.file=matrix.bin)
printf '%b' "$matrix_header\167\034$matrix_data" >matrix.bin
compare TriangularMatrixParser "${matrix_args[@]}"
printf '%b' "$matrix_header\167\040$matrix_data" >matrix.bin
compare 'TriangularMatrixParser with unread block bytes' "${matrix_args[@]}"
printf '%b' "$matrix_header\167\001\000\171\167\000\172\000\000\000\037${matrix_data#\\000}" >matrix.bin
compare 'TriangularMatrixParser with an int split across blocks' "${matrix_args[@]}"

king_args=("$configs/ed_e2e.txt" init.king.file=king.map)
printf 'node a\nnode b\n١, ２, 4\n' >king.map
compare 'KingParser with Unicode router IDs' "${king_args[@]}"
printf 'node a\nnode b\n+٠१, ２, 4\n' >king.map
compare 'KingParser with signed, mixed-script router IDs' "${king_args[@]}"
echo "Stock role registration and component smoke checks passed"

reject_transport() {
    local expected=$1 java_status=0 rust_status=0
    shift
    java -Dstderr.encoding=UTF-8 peersim.Simulator "$@" >java.stdout 2>java.stderr || java_status=$?
    "$bin/peersim" "$@" >rust.stdout 2>rust.stderr || rust_status=$?
    test "$java_status" -eq 1 && test "$rust_status" -eq 1 || return 1
    diff -u java.stdout rust.stdout
    grep -Fxq "Exception in thread \"main\" $expected" java.stderr
    grep -Fxq "Exception in thread \"main\" $expected" rust.stderr
}

printf 'node a\nnode b\n𝟙, 2, 4\n' >king.map
reject_transport 'java.lang.NumberFormatException: For input string: "𝟙"' "${king_args[@]}"
printf 'node a\nnode b\n２１４７４８３６４８, 2, 4\n' >king.map
reject_transport 'java.lang.NumberFormatException: For input string: "２１４７４８３６４８"' "${king_args[@]}"
printf '%b' "$matrix_header\167\040${matrix_data%\\014}" >matrix.bin
reject_transport 'java.lang.RuntimeException: unexpected EOF in middle of data block' "${matrix_args[@]}"
printf '%b' "$matrix_header\167\033${matrix_data%\\014}" >matrix.bin
reject_transport 'java.lang.RuntimeException' "${matrix_args[@]}"
printf '%b' "$matrix_header\172\000\000" >matrix.bin
reject_transport 'java.lang.RuntimeException: unexpected EOF while reading block data header' "${matrix_args[@]}"
echo "Stock transport parser error checks passed"

# The trace harness overrides random and simulation.eventqueue.
reject() {
    local expected=$1 arg=$2 java_status=0 rust_status=0
    java peersim.Simulator "$configs/ed_basic.txt" "$arg" >java.stdout 2>java.stderr || java_status=$?
    "$bin/peersim" "$configs/ed_basic.txt" "$arg" >rust.stdout 2>rust.stderr || rust_status=$?
    test "$java_status" -eq 1 && test "$rust_status" -eq 1 || return 1
    diff -u java.stdout rust.stdout
    grep -Fq "$expected" java.stderr
    grep -Fq "$expected" rust.stderr
}

reject java.lang.ExceptionInInitializerError random=ExtendedRandom
reject java.lang.ExceptionInInitializerError random=IdleProtocol
reject java.lang.ClassCastException simulation.eventqueue=IdleProtocol
reject peersim.config.IllegalParameterException simulation.eventqueue=ExtendedRandom
reject peersim.config.IllegalParameterException simulation.eventqueue=NoSuchQueue
echo 'valid=value' >control.bad
for class in TaggedOutputStream ConfigProperties ParsedProperties; do
    reject java.lang.ClassCastException "control.bad=$class"
done

java_status=0
rust_status=0
java peersim.rangesim.RangeSimulator /work/crates/peersim-range/tests/sweep.conf random=ExtendedRandom >java.stdout 2>java.stderr || java_status=$?
"$bin/rangesim" /work/crates/peersim-range/tests/sweep.conf random=ExtendedRandom >rust.stdout 2>rust.stderr || rust_status=$?
test "$java_status" -eq 1
test "$rust_status" -eq 1
diff -u java.stdout rust.stdout
grep -Fq java.lang.ExceptionInInitializerError java.stderr
grep -Fq java.lang.ExceptionInInitializerError rust.stderr
echo "Stock constructor error checks passed"
